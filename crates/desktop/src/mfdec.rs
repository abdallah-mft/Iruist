//! H.264 decoding with the Windows Media Foundation decoder (built into
//! Windows, any profile, hardware-assisted). openh264 cannot follow the
//! reference handling of some phone encoders (MediaTek High profile).

use std::mem::ManuallyDrop;

use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::core::Result;

use crate::render::Yuv;

pub struct MfDecoder {
    mft: IMFTransform,
    /// Plane layout of the current output type.
    w: usize,
    h: usize,
    stride: usize,
    plane_h: usize,
    out_size: u32,
    time: i64,
}

impl MfDecoder {
    pub fn new() -> Result<Self> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)?;
            let mft: IMFTransform = CoCreateInstance(&CLSID_MSH264DecoderMFT, None, CLSCTX_INPROC_SERVER)?;
            if let Ok(a) = mft.GetAttributes() {
                // Emit every frame as soon as it is decoded (no reorder delay).
                let _ = a.SetUINT32(&CODECAPI_AVLowLatencyMode, 1);
            }
            let it = MFCreateMediaType()?;
            it.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            it.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            mft.SetInputType(0, &it, 0)?;
            let mut d = Self { mft, w: 0, h: 0, stride: 0, plane_h: 0, out_size: 0, time: 0 };
            d.set_output()?;
            d.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            d.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(d)
        }
    }

    /// Picks planar I420 output and reads its geometry.
    fn set_output(&mut self) -> Result<()> {
        unsafe {
            let mut i = 0;
            loop {
                let t = self.mft.GetOutputAvailableType(0, i)?;
                if t.GetGUID(&MF_MT_SUBTYPE)? == MFVideoFormat_I420 {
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
                    self.out_size = self.mft.GetOutputStreamInfo(0)?.cbSize;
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
                let out = MFCreateSample()?;
                let ob = MFCreateMemoryBuffer(self.out_size.max(1))?;
                out.AddBuffer(&ob)?;
                let mut db = [MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: ManuallyDrop::new(Some(out)),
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
                        let b = s.ConvertToContiguousBuffer()?;
                        let mut p = std::ptr::null_mut();
                        let mut len = 0u32;
                        b.Lock(&mut p, None, Some(&mut len))?;
                        let all = std::slice::from_raw_parts(p, len as usize);
                        let (st, ph) = (self.stride, self.plane_h);
                        let (ys, cs) = (st * ph, (st / 2) * (ph / 2));
                        if self.w > 0 && all.len() >= ys + 2 * cs {
                            f(Yuv {
                                w: self.w,
                                h: self.h,
                                y: &all[..ys],
                                u: &all[ys..ys + cs],
                                v: &all[ys + cs..ys + 2 * cs],
                                sy: st,
                                suv: st / 2,
                            });
                        }
                        b.Unlock()?;
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => self.set_output()?,
                    Err(e) => return Err(e),
                }
            }
        }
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
            })
            .unwrap();
        }
        println!("fed {fed} decoded {pics} in {:?}", t.elapsed());
        assert!(pics + 1 >= fed);
    }
}
