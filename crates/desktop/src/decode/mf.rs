//! H.264 decoding with the Windows Media Foundation decoder (built into
//! Windows, any profile). openh264 cannot follow the reference handling of
//! some phone encoders (MediaTek High profile).
//!
//! With a D3D11 device the decoder runs on the GPU (DXVA) and outputs NV12;
//! without one (or with IRUIST_SW_DECODE=1) it decodes on the CPU into I420.

use std::mem::ManuallyDrop;

use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::core::Result;

use crate::render::Yuv;

pub struct MfDecoder {
    mft: IMFTransform,
    /// Keeps the GPU device alive while the decoder uses it.
    _gpu: Option<(windows::Win32::Graphics::Direct3D11::ID3D11Device, IMFDXGIDeviceManager)>,
    /// Output is NV12 (GPU) rather than I420 (CPU).
    nv12: bool,
    /// The decoder allocates output samples itself (GPU mode).
    provides: bool,
    /// De-interleaved chroma for NV12 output.
    u: Vec<u8>,
    v: Vec<u8>,
    /// Plane layout of the current output type.
    w: usize,
    h: usize,
    stride: usize,
    plane_h: usize,
    out_size: u32,
    time: i64,
}

/// Set after the GPU path failed: CPU decoding from then on.
static FORCE_CPU: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static GPU_ERRORS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

impl MfDecoder {
    pub fn new() -> Result<Self> {
        use std::sync::atomic::Ordering;
        let sw = FORCE_CPU.load(Ordering::Relaxed) || std::env::var("IRUIST_SW_DECODE").as_deref() == Ok("1");
        if !sw {
            match Self::create(true) {
                Ok(d) => return Ok(d),
                Err(e) => {
                    tracing::warn!("GPU decoding unavailable ({e}); using the CPU");
                    FORCE_CPU.store(true, Ordering::Relaxed);
                }
            }
        }
        Self::create(false)
    }

    /// A decode error happened: three on the GPU path switch to the CPU for good.
    pub fn note_error(&self) {
        use std::sync::atomic::Ordering;
        if self.nv12 && GPU_ERRORS.fetch_add(1, Ordering::Relaxed) + 1 >= 3 {
            tracing::warn!("GPU decoding keeps failing; switching to the CPU");
            FORCE_CPU.store(true, Ordering::Relaxed);
        }
    }

    #[cfg(test)]
    pub fn on_gpu(&self) -> bool {
        self.nv12
    }

    fn create(use_gpu: bool) -> Result<Self> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)?;
            let mft: IMFTransform = CoCreateInstance(&CLSID_MSH264DecoderMFT, None, CLSCTX_INPROC_SERVER)?;
            if let Ok(a) = mft.GetAttributes() {
                // Emit every frame as soon as it is decoded (no reorder delay).
                let _ = a.SetUINT32(&CODECAPI_AVLowLatencyMode, 1);
            }
            let gpu = if use_gpu {
                Some(attach_gpu(&mft).ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_NOTIMPL))?)
            } else {
                None
            };
            let it = MFCreateMediaType()?;
            it.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            it.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            mft.SetInputType(0, &it, 0)?;
            let nv12 = gpu.is_some();
            let mut d = Self {
                mft, _gpu: gpu, nv12, provides: false, u: Vec::new(), v: Vec::new(),
                w: 0, h: 0, stride: 0, plane_h: 0, out_size: 0, time: 0,
            };
            d.set_output()?;
            d.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            d.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(d)
        }
    }

    /// Picks NV12 (GPU) or planar I420 (CPU) output and reads its geometry.
    fn set_output(&mut self) -> Result<()> {
        let want = if self.nv12 { MFVideoFormat_NV12 } else { MFVideoFormat_I420 };
        unsafe {
            let mut i = 0;
            loop {
                let t = self.mft.GetOutputAvailableType(0, i)?;
                if t.GetGUID(&MF_MT_SUBTYPE)? == want {
                    self.mft.SetOutputType(0, &t, 0)?;
                    let size = t.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0);
                    let (fw, fh) = ((size >> 32) as usize, (size & 0xffff_ffff) as usize);
                    self.stride = t.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32 as isize).unwrap_or(fw as isize).unsigned_abs();
                    self.plane_h = fh;
                    // Coded size is padded to 16; the display aperture is the real picture.
                    let mut area = MFVideoArea::default();
                    let blob = std::slice::from_raw_parts_mut(&mut area as *mut _ as *mut u8, size_of::<MFVideoArea>());
                    let (w, h) = if t.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, blob, None).is_ok() && area.Area.cx > 0 {
                        (area.Area.cx as usize, area.Area.cy as usize)
                    } else {
                        (fw, fh)
                    };
                    self.w = w.min(fw);
                    self.h = h.min(fh);
                    let info = self.mft.GetOutputStreamInfo(0)?;
                    self.out_size = info.cbSize;
                    self.provides = info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32) != 0;
                    return Ok(());
                }
                i += 1;
            }
        }
    }

    /// Feeds one Annex B access unit; calls `f` for every decoded picture.
    pub fn decode(&mut self, data: &[u8], mut f: impl FnMut(Yuv)) -> Result<()> {
        unsafe {
            let buf = MFCreateMemoryBuffer(data.len() as u32)?;
            let mut p = std::ptr::null_mut();
            buf.Lock(&mut p, None, None)?;
            std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
            buf.Unlock()?;
            buf.SetCurrentLength(data.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buf)?;
            sample.SetSampleTime(self.time)?;
            sample.SetSampleDuration(333_333)?;
            self.time += 333_333;
            if let Err(e) = self.mft.ProcessInput(0, &sample, 0) {
                if e.code() != MF_E_NOTACCEPTING {
                    return Err(e);
                }
                self.drain(&mut f)?;
                self.mft.ProcessInput(0, &sample, 0)?;
            }
            self.drain(&mut f)
        }
    }

    fn drain(&mut self, f: &mut impl FnMut(Yuv)) -> Result<()> {
        unsafe {
            loop {
                let out = if self.provides {
                    None
                } else {
                    let out = MFCreateSample()?;
                    let ob = MFCreateMemoryBuffer(self.out_size.max(1))?;
                    out.AddBuffer(&ob)?;
                    Some(out)
                };
                let mut db = [MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: ManuallyDrop::new(out),
                    dwStatus: 0,
                    pEvents: ManuallyDrop::new(None),
                }];
                let mut status = 0u32;
                let r = self.mft.ProcessOutput(0, &mut db, &mut status);
                let sample = ManuallyDrop::take(&mut db[0].pSample);
                drop(ManuallyDrop::take(&mut db[0].pEvents));
                match r {
                    Ok(()) => {
                        let Some(s) = sample else { continue };
                        let b = s.GetBufferByIndex(0)?;
                        // 2D lock gives the real pitch (GPU surfaces are padded); MF copies the
                        // GPU picture to memory here.
                        let b2: Option<IMF2DBuffer> = windows::core::Interface::cast(&b).ok();
                        let mut p = std::ptr::null_mut();
                        let mut pitch = 0i32;
                        let mut len = 0u32;
                        let locked2d = match &b2 {
                            Some(b2) => b2.Lock2D(&mut p, &mut pitch).is_ok(),
                            None => false,
                        };
                        if !locked2d {
                            b.Lock(&mut p, None, Some(&mut len))?;
                            pitch = self.stride as i32;
                        }
                        let st = pitch.unsigned_abs() as usize;
                        let ph = self.plane_h;
                        let ys = st * ph;
                        if self.nv12 {
                            let all = std::slice::from_raw_parts(p, ys + st * (ph / 2));
                            let (cw, ch) = (self.w / 2, self.h / 2);
                            self.u.resize(cw * ch, 0);
                            self.v.resize(cw * ch, 0);
                            for r in 0..ch {
                                let row = &all[ys + r * st..ys + r * st + cw * 2];
                                let (u, v) = (&mut self.u[r * cw..(r + 1) * cw], &mut self.v[r * cw..(r + 1) * cw]);
                                for (i, uv) in row.chunks_exact(2).enumerate() {
                                    u[i] = uv[0];
                                    v[i] = uv[1];
                                }
                            }
                            if self.w > 0 {
                                f(Yuv { w: self.w, h: self.h, y: &all[..ys], u: &self.u, v: &self.v, sy: st, suv: cw });
                            }
                        } else {
                            let cs = (st / 2) * (ph / 2);
                            let all = std::slice::from_raw_parts(p, ys + 2 * cs);
                            if self.w > 0 && (locked2d || len as usize >= ys + 2 * cs) {
                                f(Yuv { w: self.w, h: self.h, y: &all[..ys], u: &all[ys..ys + cs], v: &all[ys + cs..ys + 2 * cs], sy: st, suv: st / 2 });
                            }
                        }
                        if locked2d {
                            b2.unwrap().Unlock2D()?;
                        } else {
                            b.Unlock()?;
                        }
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => self.set_output()?,
                    Err(e) => return Err(e),
                }
            }
        }
    }
}

/// Hands the decoder a D3D11 device so it decodes on the GPU. None when there is no
/// suitable GPU or the decoder refuses; decoding then stays on the CPU.
unsafe fn attach_gpu(
    mft: &IMFTransform,
) -> Option<(windows::Win32::Graphics::Direct3D11::ID3D11Device, IMFDXGIDeviceManager)> {
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::core::Interface;
    unsafe {
        let aware = mft.GetAttributes().ok()?.GetUINT32(&MF_SA_D3D11_AWARE).unwrap_or(0) != 0;
        if !aware {
            return None;
        }
        let mut dev: Option<ID3D11Device> = None;
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            windows::Win32::Foundation::HMODULE::default(),
            D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut dev),
            None,
            None,
        )
        .ok()?;
        let dev = dev?;
        // The decoder uses the device from its own threads.
        if let Ok(mt) = dev.cast::<ID3D11Multithread>() {
            let _ = mt.SetMultithreadProtected(true);
        }
        let mut token = 0u32;
        let mut mgr: Option<IMFDXGIDeviceManager> = None;
        MFCreateDXGIDeviceManager(&mut token, &mut mgr).ok()?;
        let mgr = mgr?;
        mgr.ResetDevice(&dev, token).ok()?;
        if mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, mgr.as_raw() as usize).is_err() {
            return None;
        }
        tracing::info!("H.264 decoding on the GPU (D3D11)");
        Some((dev, mgr))
    }
}

impl Drop for MfDecoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    /// Replays a capture (`[u32 BE len][video packet]...`) from IRUIST_CAPTURE.
    #[test]
    fn decodes_capture() {
        let Ok(path) = std::env::var("IRUIST_CAPTURE") else { return };
        let d = std::fs::read(path).unwrap();
        let mut dec = super::MfDecoder::new().unwrap();
        println!("gpu: {}", dec.on_gpu());
        let (mut i, mut fed, mut pics, mut synced) = (0, 0, 0, false);
        let t = std::time::Instant::now();
        while i < d.len() {
            let n = u32::from_be_bytes(d[i..i + 4].try_into().unwrap()) as usize;
            let b = &d[i + 4..i + 4 + n];
            i += 4 + n;
            synced |= b[1] & 1 == 1;
            if !synced {
                continue;
            }
            fed += 1;
            dec.decode(&b[10..], |y| {
                assert!(y.w >= 1280 && y.h >= 720);
                pics += 1;
                if pics == 100 {
                    // Fingerprint to compare GPU and CPU output: mean of Y, U, V over the picture.
                    let mean = |p: &[u8], w: usize, h: usize, s: usize| {
                        (0..h).map(|r| p[r * s..r * s + w].iter().map(|&v| v as u64).sum::<u64>()).sum::<u64>() as f64 / (w * h) as f64
                    };
                    println!(
                        "frame100 {}x{} Y {:.2} U {:.2} V {:.2}",
                        y.w, y.h, mean(y.y, y.w, y.h, y.sy), mean(y.u, y.w / 2, y.h / 2, y.suv), mean(y.v, y.w / 2, y.h / 2, y.suv)
                    );
                }
            })
            .unwrap();
        }
        println!("fed {fed} decoded {pics} in {:?}", t.elapsed());
        assert!(pics + 1 >= fed);
    }
}
