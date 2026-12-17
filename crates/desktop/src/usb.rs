//! Zero-config USB: when an Android phone with USB debugging is plugged in,
//! set up `adb reverse` for the HTTP port and open Chrome on the phone.

use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use crate::{APP_PORT, HTTP_PORT};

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
            let rule = format!("tcp:{HTTP_PORT}");
            let app_rule = format!("tcp:{APP_PORT}");
            let mut ready: HashSet<String> = HashSet::new();
            loop {
                let devices: Vec<(String, String)> = adb(&adb_path, &["devices"])
                    .unwrap_or_default()
                    .lines()
                    .skip(1)
                    .filter_map(|l| {
                        let mut it = l.split_whitespace();
                        Some((it.next()?.to_string(), it.next()?.to_string()))
                    })
                    .collect();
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
                    if list.contains(&rule) && list.contains(&app_rule) && ready.contains(serial) {
                        continue;
                    }
                    if adb(&adb_path, &["-s", serial, "reverse", &rule, &rule]).is_none()
                        || adb(&adb_path, &["-s", serial, "reverse", &app_rule, &app_rule]).is_none()
                    {
                        continue;
                    }
                    if ready.insert(serial.clone()) {
                        let has_app = adb(&adb_path, &["-s", serial, "shell", "pm", "list", "packages", "app.iruist"])
                            .is_some_and(|o| o.contains("package:app.iruist"));
                        if has_app {
                            tracing::info!("phone {serial} on USB: starting the Iruist app");
                            let _ = adb(&adb_path, &["-s", serial, "shell", "am", "start", "-n", "app.iruist/.MainActivity", "--ez", "usb", "true"]);
                        } else {
                            tracing::info!("phone {serial} on USB: opening Chrome");
                            let url = format!("http://localhost:{HTTP_PORT}/");
                            let _ = adb(
                                &adb_path,
                                &["-s", serial, "shell", "am", "start", "-a", "android.intent.action.VIEW", "-d", &url, "com.android.chrome"],
                            );
                        }
                    }
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        })
        .expect("spawn usb thread");
}
