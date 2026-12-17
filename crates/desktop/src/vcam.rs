//! Virtual webcam output via softcam (DirectShow, MIT, third_party/softcam).
//!
//! The DLL is loaded at runtime so the app still runs (preview only) when it
//! is missing. It must be registered once with `scripts/install-vcam.bat`.

use std::ffi::c_void;
use std::path::PathBuf;

use libloading::{Library, Symbol};

type CreateFn = unsafe extern "C" fn(i32, i32, f32) -> *mut c_void;
type DeleteFn = unsafe extern "C" fn(*mut c_void);
type SendFn = unsafe extern "C" fn(*mut c_void, *const c_void);
type ConnectedFn = unsafe extern "C" fn(*mut c_void) -> bool;

pub struct VirtualCamera {
    lib: Library,
    handle: *mut c_void,
    pub width: u32,
    pub height: u32,
}

// The softcam handle is a plain pointer to a process-wide shared-memory
// object; it is only used from the render thread that owns this value.
unsafe impl Send for VirtualCamera {}

fn candidates() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Ok(p) = std::env::var("IRUIST_SOFTCAM_DLL") {
        v.push(PathBuf::from(p));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            v.push(dir.join("softcam.dll"));
        }
    }
    v.push(PathBuf::from("third_party/softcam/dist/bin/x64/softcam.dll"));
    v.push(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../third_party/softcam/dist/bin/x64/softcam.dll")));
    v
}

impl VirtualCamera {
    pub fn open(width: u32, height: u32) -> anyhow::Result<Self> {
        let mut last_err = None;
        for p in candidates() {
            if !p.exists() {
                continue;
            }
            match unsafe { Library::new(&p) } {
                Ok(lib) => {
                    let handle = unsafe {
                        let create: Symbol<CreateFn> = lib.get(b"scCreateCamera")?;
                        // framerate 0 = deliver immediately (real-time source).
                        create(width as i32, height as i32, 0.0)
                    };
                    if handle.is_null() {
                        anyhow::bail!("scCreateCamera failed (another Iruist/softcam instance running?)");
                    }
                    tracing::info!(path = %p.display(), "virtual camera ready {width}x{height}");
                    return Ok(Self { lib, handle, width, height });
                }
                Err(e) => last_err = Some(e),
            }
        }
        match last_err {
            Some(e) => Err(e.into()),
            None => anyhow::bail!("softcam.dll not found; build it with scripts/build-vcam.bat"),
        }
    }

    /// `bgr` is top-down 24-bit BGR, `width * height * 3` bytes.
    pub fn send(&self, bgr: &[u8]) {
        assert_eq!(bgr.len(), (self.width * self.height * 3) as usize);
        unsafe {
            if let Ok(f) = self.lib.get::<SendFn>(b"scSendFrame") {
                f(self.handle, bgr.as_ptr() as *const c_void);
            }
        }
    }

    pub fn is_connected(&self) -> bool {
        unsafe { self.lib.get::<ConnectedFn>(b"scIsConnected").map(|f| f(self.handle)).unwrap_or(false) }
    }
}

impl Drop for VirtualCamera {
    fn drop(&mut self) {
        unsafe {
            if let Ok(f) = self.lib.get::<DeleteFn>(b"scDeleteCamera") {
                f(self.handle);
            }
        }
    }
}
