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
    // Developer checkout: scripts\build-softcam.ps1 output, then a plain softcam build.
    v.push(PathBuf::from("target/softcam-iruist/softcam.dll"));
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

/// Class ids of the virtual camera filter: Iruist's own build, then plain softcam
/// (developer checkouts register that one).
const CLSIDS: [&str; 2] = ["{BB1618B3-9035-478B-BDC3-24F78C7D970E}", "{AEF3B972-5FA5-4647-9571-358EB472BC9E}"];

/// Is the virtual camera registered with Windows (so apps can list it)?
pub fn camera_registered() -> bool {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CLASSES_ROOT, RRF_RT_REG_SZ};
    use windows::core::HSTRING;
    CLSIDS.iter().any(|id| {
        let key = HSTRING::from(format!("CLSID\\{id}\\InprocServer32"));
        let mut buf = [0u16; 520];
        let mut len = (buf.len() * 2) as u32;
        let ok = unsafe {
            RegGetValueW(HKEY_CLASSES_ROOT, &key, None, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut len))
        }
        .is_ok();
        ok && {
            let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
            std::path::Path::new(&String::from_utf16_lossy(&buf[..n])).exists()
        }
    })
}

/// Register the virtual camera that sits next to the exe (one admin prompt).
pub fn setup_camera() {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    use windows::core::{HSTRING, w};
    let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.to_path_buf())) else { return };
    let (tool, dll) = (dir.join("softcam_installer.exe"), dir.join("softcam.dll"));
    if !tool.exists() || !dll.exists() {
        tracing::warn!("camera setup: softcam_installer.exe or softcam.dll missing next to the exe");
        return;
    }
    let args = HSTRING::from(format!("register \"{}\"", dll.display()));
    let r = unsafe { ShellExecuteW(None, w!("runas"), &HSTRING::from(tool.as_os_str()), &args, &HSTRING::from(dir.as_os_str()), SW_HIDE) };
    tracing::info!("camera setup started ({})", r.0 as isize);
}
