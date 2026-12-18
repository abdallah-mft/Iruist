//! Zero-config USB: when an Android phone with USB debugging is plugged in,
//! set up `adb reverse` for the phone app's port, install or update the app from the APK
//! next to the exe, and start it.

use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use crate::APP_PORT;

fn find_adb() -> Option<PathBuf> {
    let mut c = Vec::new();
    if let Ok(p) = std::env::var("IRUIST_ADB") {
        c.push(PathBuf::from(p));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            c.push(d.join("platform-tools/adb.exe"));
            c.push(d.join("adb.exe"));
        }
    }
    c.push(PathBuf::from("tools/platform-tools/adb.exe"));
    c.push(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/platform-tools/adb.exe")));
    c.push(PathBuf::from(r"C:\platform-tools\adb.exe"));
    if let Some(l) = std::env::var_os("LOCALAPPDATA") {
        c.push(PathBuf::from(l).join(r"Android\Sdk\platform-tools\adb.exe"));
    }
    c.into_iter().find(|p| p.exists()).or_else(|| {
        Command::new("adb").arg("version").output().ok().filter(|o| o.status.success()).map(|_| "adb".into())
    })
}

fn adb(adb: &PathBuf, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(adb);
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn spawn() {
    std::thread::Builder::new()
        .name("usb".into())
        .spawn(|| {
            let Some(adb_path) = find_adb() else {
                tracing::info!("adb not found: USB mode needs Android platform-tools");
                return;
            };
            tracing::info!("USB mode: watching for phones via {}", adb_path.display());
            let app_rule = format!("tcp:{APP_PORT}");
            let mut ready: HashSet<String> = HashSet::new();
            // `adb track-devices` reports plug/unplug as it happens, so no adb process is started
            // every few seconds. A slow 30 s re-check repairs reverse rules lost some other way.
            let (tx, rx) = std::sync::mpsc::channel::<Vec<(String, String)>>();
            {
                let adb_path = adb_path.clone();
                std::thread::Builder::new()
                    .name("adb-track".into())
                    .spawn(move || loop {
                        track_devices(&adb_path, &tx);
                        if tx.send(list_devices(&adb_path)).is_err() {
                            return;
                        }
                        std::thread::sleep(Duration::from_secs(3));
                    })
                    .expect("spawn adb-track thread");
            }
            let mut devices: Vec<(String, String)> = Vec::new();
            loop {
                match rx.recv_timeout(Duration::from_secs(30)) {
                    Ok(d) => devices = d,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(_) => return,
                }
                ready.retain(|s| devices.iter().any(|(d, st)| d == s && st == "device"));
                for (serial, st) in &devices {
                    if st == "unauthorized" && !ready.contains(serial) {
                        tracing::warn!("phone {serial}: accept the 'Allow USB debugging' prompt on the phone");
                        continue;
                    }
                    if st != "device" {
                        continue;
                    }
                    let list = adb(&adb_path, &["-s", serial, "reverse", "--list"]).unwrap_or_default();
                    if list.contains(&app_rule) && ready.contains(serial) {
                        continue;
                    }
                    // Only the phone app's port. Never the panel port: any app on the phone could use it.
                    let _ = adb(&adb_path, &["-s", serial, "reverse", "--remove", &format!("tcp:{}", crate::HTTP_PORT)]);
                    if adb(&adb_path, &["-s", serial, "reverse", &app_rule, &app_rule]).is_none() {
                        continue;
                    }
                    if ready.insert(serial.clone()) {
                        install_or_update(&adb_path, serial);
                        tracing::info!("phone {serial} on USB: starting the Iruist app");
                        let _ = adb(&adb_path, &["-s", serial, "shell", "am", "start", "-n", "app.iruist/.MainActivity", "--ez", "usb", "true"]);
                    }
                }
            }
        })
        .expect("spawn usb thread");
}

/// versionName of the installed phone app, if any.
fn phone_version(adb_path: &PathBuf, serial: &str) -> Option<String> {
    let out = adb(adb_path, &["-s", serial, "shell", "dumpsys", "package", "app.iruist"])?;
    out.lines().find_map(|l| l.trim().strip_prefix("versionName=").map(|v| v.trim().to_string()))
}

/// No app, or an older one: install the APK that ships next to iruist.exe. USB debugging
/// was already allowed on the phone for this PC.
fn install_or_update(adb_path: &PathBuf, serial: &str) {
    let Some(apk) = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("Iruist.apk"))).filter(|p| p.exists()) else {
        return;
    };
    let mine = env!("CARGO_PKG_VERSION");
    let theirs = phone_version(adb_path, serial);
    if theirs.as_deref().is_some_and(|v| !crate::update::newer(mine, v)) {
        return;
    }
    tracing::info!("phone {serial} on USB: installing the Iruist app {mine} (phone has {})", theirs.as_deref().unwrap_or("none"));
    let apk = apk.to_string_lossy().to_string();
    match adb(adb_path, &["-s", serial, "install", "-r", &apk]) {
        Some(o) if o.contains("Success") => tracing::info!("phone {serial}: app installed"),
        o => tracing::warn!("phone {serial}: app install failed: {}", o.unwrap_or_default().trim()),
    }
}

fn list_devices(adb_path: &PathBuf) -> Vec<(String, String)> {
    adb(adb_path, &["devices"]).map(|o| parse_devices(&o, 1)).unwrap_or_default()
}

fn parse_devices(text: &str, skip: usize) -> Vec<(String, String)> {
    text.lines()
        .skip(skip)
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            Some((it.next()?.to_string(), it.next()?.to_string()))
        })
        .collect()
}

/// Runs `adb track-devices` until it ends, sending the device list on every change.
/// Output is a stream of blocks: 4 hex digits (length) then that many bytes of `serial\tstate\n`.
fn track_devices(adb_path: &PathBuf, tx: &std::sync::mpsc::Sender<Vec<(String, String)>>) {
    use std::io::Read;
    let mut cmd = Command::new(adb_path);
    cmd.arg("track-devices").stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let Ok(mut child) = cmd.spawn() else { return };
    #[cfg(windows)]
    end_with_app(&child);
    let Some(mut out) = child.stdout.take() else { return };
    loop {
        let mut len = [0u8; 4];
        if out.read_exact(&mut len).is_err() {
            break;
        }
        let Some(n) = std::str::from_utf8(&len).ok().and_then(|h| usize::from_str_radix(h, 16).ok()) else { break };
        let mut body = vec![0u8; n];
        if out.read_exact(&mut body).is_err() {
            break;
        }
        if tx.send(parse_devices(&String::from_utf8_lossy(&body), 0)).is_err() {
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Put a child in a job that is closed when this app exits, so the child dies with it.
/// Its own children (the adb server) may break away and keep running for other tools.
#[cfg(windows)]
fn end_with_app(child: &std::process::Child) {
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
