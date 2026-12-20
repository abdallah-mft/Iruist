//! Virtual webcam on Linux: a v4l2loopback device labelled "Iruist Camera".
//!
//! The kernel module is set up once, by the package or by `setup_camera` (one password
//! prompt). This side opens the device, sets the picture format (YUYV, which every V4L2
//! app reads) and writes frames. Whether an app is reading is seen with inotify: readers
//! open and close the device node, and only then are the open files in /proc counted.

use std::cell::{Cell, RefCell};
use std::ffi::CString;
use std::fs::File;
use std::io::Write;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use rayon::prelude::*;

const LABEL: &str = "Iruist Camera";
/// Installed by the package; run through pkexec.
const SETUP: &str = "/usr/lib/iruist/iruist-camera-setup";
/// Readers are counted again at least this often, in case an inotify event was missed.
const RESCAN: Duration = Duration::from_secs(10);

/// The v4l2loopback device with our label, as /dev/videoN.
fn find_device() -> Option<PathBuf> {
    std::fs::read_dir("/sys/class/video4linux").ok()?.flatten().find_map(|e| {
        let name = std::fs::read_to_string(e.path().join("name")).ok()?;
        (name.trim() == LABEL).then(|| Path::new("/dev").join(e.file_name()))
    })
}

/// struct v4l2_pix_format
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct PixFormat {
    width: u32,
    height: u32,
    pixelformat: u32,
    field: u32,
    bytesperline: u32,
    sizeimage: u32,
    colorspace: u32,
    priv_: u32,
    flags: u32,
    ycbcr_enc: u32,
    quantization: u32,
    xfer_func: u32,
}

/// struct v4l2_format on 64-bit systems: the type, padding, then a 200-byte union.
#[repr(C)]
#[derive(Clone, Copy)]
struct Format {
    kind: u32,
    _pad: u32,
    pix: PixFormat,
    _rest: [u8; 200 - size_of::<PixFormat>()],
}

const _: () = assert!(size_of::<Format>() == 208, "v4l2_format layout of 64-bit Linux");

/// _IOWR('V', 5, struct v4l2_format)
const VIDIOC_S_FMT: libc::c_ulong = (3 << 30) | ((size_of::<Format>() as libc::c_ulong) << 16) | ((b'V' as libc::c_ulong) << 8) | 5;
/// _IOR('V', 0, struct v4l2_capability), 104 bytes
const VIDIOC_QUERYCAP: libc::c_ulong = (2 << 30) | (104 << 16) | ((b'V' as libc::c_ulong) << 8);
/// _IOW('V', 18, int)
const VIDIOC_STREAMON: libc::c_ulong = (1 << 30) | ((size_of::<libc::c_int>() as libc::c_ulong) << 16) | ((b'V' as libc::c_ulong) << 8) | 18;
const V4L2_BUF_TYPE_VIDEO_OUTPUT: u32 = 2;
const V4L2_FIELD_NONE: u32 = 1;
const V4L2_PIX_FMT_YUYV: u32 = u32::from_le_bytes(*b"YUYV");
const V4L2_COLORSPACE_SMPTE170M: u32 = 1;

pub struct VirtualCamera {
    file: File,
    yuyv: RefCell<Vec<u8>>,
    readers: Readers,
    pub width: u32,
    pub height: u32,
}

impl VirtualCamera {
    pub fn open(width: u32, height: u32) -> anyhow::Result<Self> {
        if width % 2 != 0 {
            bail!("the picture width must be even for YUYV");
        }
        let dev = find_device().context("no \"Iruist Camera\" device: set up the camera first (v4l2loopback)")?;
        let open = || File::options().read(true).write(true).open(&dev).with_context(|| format!("open {}", dev.display()));
        let mut file = open()?;
        let mut fmt = Format {
            kind: V4L2_BUF_TYPE_VIDEO_OUTPUT,
            _pad: 0,
            pix: PixFormat {
                width,
                height,
                pixelformat: V4L2_PIX_FMT_YUYV,
                field: V4L2_FIELD_NONE,
                bytesperline: width * 2,
                sizeimage: width * height * 2,
                colorspace: V4L2_COLORSPACE_SMPTE170M,
                ..Default::default()
            },
            _rest: [0; 200 - size_of::<PixFormat>()],
        };
        let request = fmt;
        let set = |file: &File, fmt: &mut Format| {
            // v4l2loopback 0.12 refreshes the caps the kernel checks S_FMT against only on
            // QUERYCAP: ask first, or S_FMT fails with EINVAL even when output is free.
            let mut cap = [0u8; 104];
            // SAFETY: VIDIOC_QUERYCAP writes one 104-byte struct v4l2_capability into `cap`.
            unsafe { libc::ioctl(file.as_raw_fd(), VIDIOC_QUERYCAP, cap.as_mut_ptr()) };
            // SAFETY: VIDIOC_S_FMT reads and writes one struct v4l2_format, which `fmt` is.
            unsafe { libc::ioctl(file.as_raw_fd(), VIDIOC_S_FMT, fmt as *mut Format) >= 0 }
        };
        if !set(&file, &mut fmt) {
            let err = std::io::Error::last_os_error();
            // v4l2loopback 0.12 (Ubuntu 24.04) only frees the output side again when a writer
            // that used STREAMON closes. We write(), so after Iruist exits the device offers
            // neither output nor capture, and this fails with EINVAL until the module is
            // reloaded. STREAMON marks this opener a writer even when it fails; closing it
            // then frees the output side.
            if err.raw_os_error() != Some(libc::EINVAL) {
                bail!("{}: setting the picture format failed: {err}", dev.display());
            }
            mark_writer(&file);
            drop(file);
            file = open()?;
            fmt = request;
            if !set(&file, &mut fmt) {
                bail!("{}: setting the picture format failed: {}", dev.display(), std::io::Error::last_os_error());
            }
            tracing::info!("virtual camera: freed the output side left stuck by an earlier run");
        }
        let cam = Self {
            file,
            yuyv: RefCell::new(vec![0; (width * height * 2) as usize]),
            readers: Readers::new(&dev),
            width,
            height,
        };
        // Apps list the camera once it has had a first picture (v4l2loopback exclusive_caps).
        cam.write_black();
        tracing::info!(path = %dev.display(), "virtual camera ready {width}x{height}");
        Ok(cam)
    }

    fn write_black(&self) {
        let mut buf = self.yuyv.borrow_mut();
        for px in buf.chunks_exact_mut(4) {
            px.copy_from_slice(&[16, 128, 16, 128]);
        }
        let _ = (&self.file).write_all(&buf);
    }

    /// `bgr` is top-down 24-bit BGR, `width * height * 3` bytes.
    pub fn send(&self, bgr: &[u8]) {
        assert_eq!(bgr.len(), (self.width * self.height * 3) as usize);
        let mut buf = self.yuyv.borrow_mut();
        bgr_to_yuyv(bgr, &mut buf, self.width as usize);
        let _ = (&self.file).write_all(&buf);
    }

    pub fn is_connected(&self) -> bool {
        self.readers.any()
    }
}

/// BT.601 studio range, the colors webcam apps assume for YUYV. Chroma is the average of
/// each pixel pair.
fn bgr_to_yuyv(bgr: &[u8], out: &mut [u8], w: usize) {
    out.par_chunks_mut(w * 2).zip(bgr.par_chunks(w * 3)).for_each(|(o, row)| {
        for (pair, px) in o.chunks_exact_mut(4).zip(row.chunks_exact(6)) {
            let (b0, g0, r0) = (px[0] as i32, px[1] as i32, px[2] as i32);
            let (b1, g1, r1) = (px[3] as i32, px[4] as i32, px[5] as i32);
            let y = |r: i32, g: i32, b: i32| (((66 * r + 129 * g + 25 * b + 128) >> 8) + 16) as u8;
            let (r, g, b) = ((r0 + r1) / 2, (g0 + g1) / 2, (b0 + b1) / 2);
            let u = (((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128) as u8;
            let v = (((112 * r - 94 * g - 18 * b + 128) >> 8) + 128) as u8;
            pair.copy_from_slice(&[y(r0, g0, b0), u, y(r1, g1, b1), v]);
        }
    });
}

/// Is any other process holding the camera open? Answered from the last count, which is
/// redone when inotify reports the device opened or closed, and every `RESCAN`.
struct Readers {
    dev: PathBuf,
    inotify: Option<OwnedFd>,
    active: Cell<bool>,
    counted: Cell<Option<Instant>>,
}

impl Readers {
    fn new(dev: &Path) -> Self {
        // SAFETY: plain syscalls; the fd is owned from here on.
        let inotify = unsafe {
            let fd = libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC);
            let path = CString::new(dev.as_os_str().as_bytes()).unwrap_or_default();
            if fd >= 0 && libc::inotify_add_watch(fd, path.as_ptr(), libc::IN_OPEN | libc::IN_CLOSE) >= 0 {
                Some(OwnedFd::from_raw_fd(fd))
            } else {
                if fd >= 0 {
                    libc::close(fd);
                }
                None
            }
        };
        Self { dev: dev.to_path_buf(), inotify, active: Cell::new(false), counted: Cell::new(None) }
    }

    fn any(&self) -> bool {
        let mut changed = self.inotify.is_none();
        if let Some(fd) = &self.inotify {
            let mut buf = [0u8; 4096];
            // SAFETY: reads into a local buffer; the fd is non-blocking.
            while unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) } > 0 {
                changed = true;
            }
        }
        if changed || self.counted.get().is_none_or(|t| t.elapsed() >= RESCAN) {
            self.counted.set(Some(Instant::now()));
            self.active.set(other_openers(&self.dev));
        }
        self.active.get()
    }
}

/// Some process other than this one has `dev` open. Processes of other users are not
/// readable and do not count, which is right: call apps run as the desktop user.
fn other_openers(dev: &Path) -> bool {
    let me = std::process::id().to_string();
    let Ok(procs) = std::fs::read_dir("/proc") else { return false };
    procs.flatten().any(|p| {
        let name = p.file_name();
        let pid = name.to_string_lossy();
        if pid == me || !pid.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        std::fs::read_dir(p.path().join("fd"))
            .map(|fds| fds.flatten().any(|fd| std::fs::read_link(fd.path()).is_ok_and(|t| t == dev)))
            .unwrap_or(false)
    })
}

/// Is the camera there for apps to list?
/// VIDIOC_STREAMON on the output side, result ignored: see [`VirtualCamera::open`].
fn mark_writer(file: &File) {
    let kind = V4L2_BUF_TYPE_VIDEO_OUTPUT as libc::c_int;
    // SAFETY: VIDIOC_STREAMON reads one int, which `kind` is.
    unsafe { libc::ioctl(file.as_raw_fd(), VIDIOC_STREAMON, &kind) };
}

impl Drop for VirtualCamera {
    /// Leave the device usable for the next run (v4l2loopback 0.12, see `open`).
    fn drop(&mut self) {
        mark_writer(&self.file);
    }
}

pub fn camera_registered() -> bool {
    find_device().is_some()
}

/// Installs and loads the camera module, now and at every boot (one password prompt; the
/// first time it may build the module, which takes a few minutes). The script ships with
/// the package; a developer checkout uses the one in the source tree. Its messages go to
/// the log.
pub fn setup_camera() {
    let script = [PathBuf::from(SETUP), PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packaging/linux/iruist-camera-setup"))]
        .into_iter()
        .find(|p| p.exists());
    let Some(script) = script else {
        tracing::warn!("camera setup: {SETUP} is missing");
        return;
    };
    std::thread::spawn(move || match std::process::Command::new("pkexec").arg(&script).output() {
        Ok(o) => {
            for line in String::from_utf8_lossy(&o.stderr).lines().filter(|l| l.starts_with("iruist-camera-setup")) {
                tracing::info!("{line}");
            }
            if o.status.success() {
                tracing::info!("camera setup done");
            } else {
                tracing::warn!("camera setup failed or was cancelled ({})", o.status);
            }
        }
        Err(e) => tracing::warn!("camera setup: pkexec: {e}"),
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn yuyv_colors() {
        // White, black: studio range Y 235 / 16, neutral chroma.
        let mut out = [0u8; 8];
        super::bgr_to_yuyv(&[255, 255, 255, 255, 255, 255, 0, 0, 0, 0, 0, 0], &mut out, 4);
        assert_eq!(out, [235, 128, 235, 128, 16, 128, 16, 128]);
        // Pure red: V high, U low.
        super::bgr_to_yuyv(&[0, 0, 255, 0, 0, 255, 0, 0, 255, 0, 0, 255], &mut out, 4);
        assert_eq!((out[0], out[1], out[3]), (82, 90, 240));
    }
}
