//! H.264 decoding with the system's libavcodec (FFmpeg), loaded at run time.
//!
//! Loading it instead of linking means one package works with whichever FFmpeg the
//! distribution ships (libavcodec 58 to 64: Ubuntu 22.04 and later, Debian 12 and later,
//! rolling ones like Kali).
//! Only functions and struct fields that have kept their shape across all of those
//! versions are used: the packet's data and size, the frame's planes, strides, size and
//! pixel format. Everything else goes through the options API by name.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::OnceLock;

use anyhow::{Context, bail};
use libloading::Library;

use crate::render::Yuv;

/// libavcodec sonames to try, newest first.
const LIBS: [&str; 8] = [
    "libavcodec.so.64",
    "libavcodec.so.63",
    "libavcodec.so.62",
    "libavcodec.so.61",
    "libavcodec.so.60",
    "libavcodec.so.59",
    "libavcodec.so.58",
    "libavcodec.so",
];

/// Bytes of zeros the parser may read past the end of a packet.
const PADDING: usize = 64;
/// AVERROR(EAGAIN): the decoder wants more input before it can give a picture.
const EAGAIN: c_int = -libc::EAGAIN;
/// AV_PIX_FMT_YUV420P and AV_PIX_FMT_YUVJ420P (full range): the formats phones send.
const YUV420P: c_int = 0;
const YUVJ420P: c_int = 12;

/// Start of AVPacket, unchanged since FFmpeg 1.0.
#[repr(C)]
struct Packet {
    buf: *mut c_void,
    pts: i64,
    dts: i64,
    data: *mut u8,
    size: c_int,
}

/// Start of AVFrame, unchanged since FFmpeg 1.0.
#[repr(C)]
struct Frame {
    data: [*mut u8; 8],
    linesize: [c_int; 8],
    extended_data: *mut *mut u8,
    width: c_int,
    height: c_int,
    nb_samples: c_int,
    format: c_int,
}

struct Api {
    find_decoder_by_name: unsafe extern "C" fn(*const c_char) -> *const c_void,
    alloc_context3: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    open2: unsafe extern "C" fn(*mut c_void, *const c_void, *mut *mut c_void) -> c_int,
    free_context: unsafe extern "C" fn(*mut *mut c_void),
    send_packet: unsafe extern "C" fn(*mut c_void, *const Packet) -> c_int,
    receive_frame: unsafe extern "C" fn(*mut c_void, *mut Frame) -> c_int,
    packet_alloc: unsafe extern "C" fn() -> *mut Packet,
    packet_free: unsafe extern "C" fn(*mut *mut Packet),
    frame_alloc: unsafe extern "C" fn() -> *mut Frame,
    frame_free: unsafe extern "C" fn(*mut *mut Frame),
    opt_set: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, c_int) -> c_int,
    version: u32,
    _lib: Library,
}

/// Loaded once; the library stays loaded for the life of the app.
fn api() -> anyhow::Result<&'static Api> {
    static API: OnceLock<Result<Api, String>> = OnceLock::new();
    API.get_or_init(|| load().map_err(|e| format!("{e:#}"))).as_ref().map_err(|e| anyhow::anyhow!("{e}"))
}

fn load() -> anyhow::Result<Api> {
    let lib = LIBS
        .iter()
        .find_map(|name| unsafe { Library::new(*name) }.ok())
        .context("libavcodec not found: install the libavcodec package of your distribution")?;
    // SAFETY: the signatures match FFmpeg's public headers for every supported version.
    // libavutil's functions come from the same handle: dlsym searches the library's
    // dependencies too.
    unsafe {
        macro_rules! sym {
            ($name:literal) => {
                *lib.get(concat!($name, "\0").as_bytes()).context($name)?
            };
        }
        let version: unsafe extern "C" fn() -> u32 = sym!("avcodec_version");
        Ok(Api {
            find_decoder_by_name: sym!("avcodec_find_decoder_by_name"),
            alloc_context3: sym!("avcodec_alloc_context3"),
            open2: sym!("avcodec_open2"),
            free_context: sym!("avcodec_free_context"),
            send_packet: sym!("avcodec_send_packet"),
            receive_frame: sym!("avcodec_receive_frame"),
            packet_alloc: sym!("av_packet_alloc"),
            packet_free: sym!("av_packet_free"),
            frame_alloc: sym!("av_frame_alloc"),
            frame_free: sym!("av_frame_free"),
            opt_set: sym!("av_opt_set"),
            version: version(),
            _lib: lib,
        })
    }
}

pub struct AvDecoder {
    api: &'static Api,
    ctx: *mut c_void,
    packet: *mut Packet,
    frame: *mut Frame,
    /// Access unit plus the zero padding libavcodec asks for.
    input: Vec<u8>,
}

// The pointers belong to this decoder alone and are only used by the thread that owns it.
unsafe impl Send for AvDecoder {}

impl AvDecoder {
    pub fn new() -> anyhow::Result<Self> {
        let api = api()?;
        unsafe {
            let codec = (api.find_decoder_by_name)(c"h264".as_ptr());
            if codec.is_null() {
                bail!("this libavcodec has no H.264 decoder");
            }
            let d = Self {
                api,
                ctx: (api.alloc_context3)(codec),
                packet: (api.packet_alloc)(),
                frame: (api.frame_alloc)(),
                input: Vec::new(),
            };
            if d.ctx.is_null() || d.packet.is_null() || d.frame.is_null() {
                bail!("libavcodec: out of memory");
            }
            // Hand out every picture as soon as it is decoded. Slice threads add no delay
            // (frame threads would hold back one picture per thread).
            for (k, v) in [(c"flags", c"low_delay"), (c"thread_type", c"slice"), (c"threads", c"0")] {
                (api.opt_set)(d.ctx, k.as_ptr(), v.as_ptr(), 0);
            }
            let r = (api.open2)(d.ctx, codec, std::ptr::null_mut());
            if r < 0 {
                bail!("avcodec_open2 failed ({r})");
            }
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| {
                let v = api.version;
                tracing::info!("H.264 decoding with libavcodec {}.{}.{} (CPU)", v >> 16, (v >> 8) & 0xff, v & 0xff);
            });
            Ok(d)
        }
    }

    /// Nothing to switch: decoding is always on the CPU here.
    pub fn note_error(&self) {}

    /// Feeds one Annex B access unit; calls `f` for every decoded picture.
    pub fn decode(&mut self, data: &[u8], mut f: impl FnMut(Yuv)) -> anyhow::Result<()> {
        self.input.clear();
        self.input.extend_from_slice(data);
        self.input.resize(data.len() + PADDING, 0);
        unsafe {
            let p = &mut *self.packet;
            p.data = self.input.as_mut_ptr();
            p.size = data.len() as c_int;
            // Not reference counted: libavcodec copies what it keeps.
            p.buf = std::ptr::null_mut();
            let r = (self.api.send_packet)(self.ctx, self.packet);
            p.data = std::ptr::null_mut();
            p.size = 0;
            if r < 0 && r != EAGAIN {
                bail!("avcodec_send_packet failed ({})", err_text(r));
            }
            loop {
                let r = (self.api.receive_frame)(self.ctx, self.frame);
                if r == EAGAIN {
                    return Ok(());
                }
                if r < 0 {
                    bail!("avcodec_receive_frame failed ({})", err_text(r));
                }
                let fr = &*self.frame;
                if fr.format != YUV420P && fr.format != YUVJ420P {
                    bail!("unexpected picture format {}", fr.format);
                }
                let (w, h) = (fr.width as usize, fr.height as usize);
                let (sy, suv) = (fr.linesize[0] as usize, fr.linesize[1] as usize);
                let plane = |i: usize, stride: usize, rows: usize| std::slice::from_raw_parts(fr.data[i], stride * rows);
                f(Yuv { w, h, y: plane(0, sy, h), u: plane(1, suv, h.div_ceil(2)), v: plane(2, suv, h.div_ceil(2)), sy, suv });
            }
        }
    }
}

fn err_text(code: c_int) -> String {
    // FFmpeg error codes are negated errno values or tags; errno ones read well.
    let s = unsafe { CStr::from_ptr(libc::strerror(-code)) };
    format!("{code}: {}", s.to_string_lossy())
}

impl Drop for AvDecoder {
    fn drop(&mut self) {
        unsafe {
            (self.api.frame_free)(&mut self.frame);
            (self.api.packet_free)(&mut self.packet);
            (self.api.free_context)(&mut self.ctx);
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
        let mut dec = super::AvDecoder::new().unwrap();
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
                assert!(y.w >= 640 && y.h >= 360);
                pics += 1;
            })
            .unwrap();
        }
        println!("fed {fed} decoded {pics} in {:?}", t.elapsed());
        assert!(pics + 1 >= fed);
    }
}
