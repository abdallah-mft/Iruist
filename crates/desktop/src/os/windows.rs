use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command};

use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::core::{HSTRING, PCWSTR, w};

const NO_WINDOW: u32 = 0x0800_0000;

/// No console window flashes up for a helper program.
pub fn quiet(cmd: &mut Command) -> &mut Command {
    cmd.creation_flags(NO_WINDOW)
}

/// Starts a helper that is closed when this app exits, even when it crashes. Its own
/// children (the adb server) may break away and keep running for other tools.
pub fn spawn_tied(cmd: &mut Command) -> std::io::Result<Child> {
    let child = quiet(cmd).spawn()?;
    tie(&child);
    Ok(child)
}

fn tie(child: &Child) {
    use std::os::windows::io::AsRawHandle;
    use std::sync::OnceLock;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::*;
    static JOB: OnceLock<Option<isize>> = OnceLock::new();
    let job = JOB.get_or_init(|| unsafe {
        let job = CreateJobObjectW(None, None).ok()?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const _,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
        .ok()?;
        // The handle stays open for the life of the app; the OS closes it on exit.
        Some(job.0 as isize)
    });
    if let Some(j) = job {
        unsafe {
            let _ = AssignProcessToJobObject(HANDLE(*j as _), HANDLE(child.as_raw_handle() as _));
        }
    }
}

/// Opens a web page in the default browser.
pub fn open_url(url: &str) {
    let _ = Command::new("rundll32.exe").args(["url.dll,FileProtocolHandler", url]).spawn();
}

/// Explorer with the file selected, ready to attach to a bug report.
pub fn reveal(path: &Path) {
    let _ = Command::new("explorer").arg(format!("/select,{}", path.display())).spawn();
}

/// "Microsoft Windows [Version 10.0.26100.1234]"
pub fn version() -> String {
    quiet(Command::new("cmd").args(["/c", "ver"]))
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Windows (version unknown)".into())
}

/// A window app has no console: say why it could not start instead of vanishing.
pub fn fatal(text: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("Iruist"), MB_OK | MB_ICONERROR) };
}

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_NAME: PCWSTR = w!("Iruist");

/// Start with Windows (current user, no admin): a Run entry that opens Iruist in the tray.
pub fn set_autostart(on: bool) {
    unsafe {
        if on {
            let Ok(exe) = std::env::current_exe() else { return };
            let cmd: Vec<u16> = format!("\"{}\" --tray", exe.display()).encode_utf16().chain(std::iter::once(0)).collect();
            let _ = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                RUN_NAME,
                REG_SZ.0,
                Some(cmd.as_ptr() as *const _),
                (cmd.len() * 2) as u32,
            );
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME);
        }
    }
}

pub fn autostart_on() -> bool {
    let mut size = 0u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME, RRF_RT_REG_SZ, None, None, Some(&mut size)).is_ok() }
}
