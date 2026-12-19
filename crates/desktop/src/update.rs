//! Update check against the GitHub releases of Iruist.
//!
//! Downloads go through curl (part of Windows 10 1803 and later, a dependency of the Linux
//! package), so the app needs no HTTP client of its own. The installer (setup .exe or .deb)
//! is only run when its SHA-256 matches the SHA256SUMS.txt published with the same release.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const API: &str = "https://api.github.com/repos/abdallah-mft/Iruist/releases/latest";
pub const PAGE: &str = "https://github.com/abdallah-mft/Iruist/releases/latest";
/// Only files from this repository's releases are downloaded.
const DOWNLOADS: &str = "https://github.com/abdallah-mft/Iruist/releases/download/";

#[derive(Clone)]
struct Update {
    version: String,
    setup: String,
    sums: Option<String>,
    /// available, downloading, installing or failed
    state: &'static str,
    error: String,
}

static FOUND: Mutex<Option<Update>> = Mutex::new(None);
/// Result of the last check, for the panel: "", checking, current, offline or newer.
static LAST: Mutex<&'static str> = Mutex::new("");

pub fn set_checking() {
    *LAST.lock().unwrap() = "checking";
}

pub fn last_check() -> &'static str {
    *LAST.lock().unwrap()
}

fn curl(args: &[&str]) -> Option<Vec<u8>> {
    let out = crate::os::quiet(&mut Command::new(if cfg!(windows) { "curl.exe" } else { "curl" }))
        .args(["-fsSL", "-A", "Iruist-updater", "--retry", "2"])
        .args(args)
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
}

fn parse(v: &str) -> Vec<u64> {
    v.trim().trim_start_matches('v').split(['.', '-', '+']).take(3).map(|p| p.parse().unwrap_or(0)).collect()
}

/// True when version `a` is newer than `b` (major.minor.patch, numeric).
pub fn newer(a: &str, b: &str) -> bool {
    parse(a) > parse(b)
}

/// A copy that was not installed (the portable zip, a build from source) cannot replace
/// itself: its update button opens the download page instead.
fn portable() -> bool {
    let Ok(exe) = std::env::current_exe() else { return true };
    if cfg!(windows) {
        exe.parent().is_some_and(|d| d.join("portable.txt").exists())
    } else {
        !exe.starts_with("/usr/")
    }
}

/// The release file this system installs: the Windows setup or the Debian package.
fn is_installer(name: &str) -> bool {
    if cfg!(windows) {
        name.starts_with("Iruist-Setup-") && name.ends_with(".exe")
    } else {
        name.starts_with("iruist_") && name.ends_with("_amd64.deb")
    }
}

/// Ask GitHub for the latest release. Returns true when a newer one was found.
pub fn check() -> bool {
    let (found, result) = match check_from(env!("CARGO_PKG_VERSION")) {
        None => (false, "offline"),
        Some(false) => (false, "current"),
        Some(true) => (true, "newer"),
    };
    *LAST.lock().unwrap() = result;
    found
}

/// None when GitHub could not be asked, else whether a newer release was found.
fn check_from(current: &str) -> Option<bool> {
    let Some(body) = curl(&["--max-time", "20", "-H", "Accept: application/vnd.github+json", API]) else {
        tracing::info!("update check: GitHub not reachable");
        return None;
    };
    let Ok(r) = serde_json::from_slice::<Value>(&body) else { return None };
    let Some(tag) = r["tag_name"].as_str() else { return None };
    if !newer(tag, current) {
        tracing::info!("update check: {current} is current (latest {tag})");
        return Some(false);
    }
    let assets = r["assets"].as_array().cloned().unwrap_or_default();
    let find = |want: &dyn Fn(&str) -> bool| {
        assets
            .iter()
            .find(|a| a["name"].as_str().is_some_and(want))
            .and_then(|a| a["browser_download_url"].as_str())
            .filter(|u| u.starts_with(DOWNLOADS) && !u.contains(".."))
            .map(String::from)
    };
    let Some(setup) = find(&is_installer) else { return Some(false) };
    let sums = find(&|n| n == "SHA256SUMS.txt");
    let version = tag.trim_start_matches('v').to_string();
    tracing::info!("update check: {version} available");
    let mut f = FOUND.lock().unwrap();
    // Keep a running download's state when the periodic check finds the same release.
    if f.as_ref().is_some_and(|u| u.version == version) {
        return Some(true);
    }
    *f = Some(Update { version, setup, sums, state: "available", error: String::new() });
    Some(true)
}

/// What the panel shows: null when up to date.
pub fn info() -> Value {
    match &*FOUND.lock().unwrap() {
        Some(u) => json!({
            "version": u.version,
            "state": u.state,
            "error": u.error,
            "portable": portable(),
            "page": PAGE,
        }),
        None => Value::Null,
    }
}

fn set_state(state: &'static str, error: &str) {
    if let Some(u) = FOUND.lock().unwrap().as_mut() {
        u.state = state;
        u.error = error.to_string();
    }
}

fn sha256_file(p: &Path) -> Option<String> {
    let bytes = std::fs::read(p).ok()?;
    Some(Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect())
}

/// Download, verify and start the installer. Blocking: run off the async runtime.
/// `changed` is called after every state change so the panel can redraw.
pub fn install(changed: &dyn Fn()) {
    let Some(u) = FOUND.lock().unwrap().clone() else { return };
    if u.state == "downloading" || u.state == "installing" {
        return;
    }
    // A portable copy is not installed anywhere: send the user to the download page.
    if portable() {
        crate::os::open_url(PAGE);
        return;
    }
    set_state("downloading", "");
    changed();
    match fetch_verified(&u) {
        Ok(path) => {
            set_state("installing", "");
            changed();
            if let Err(e) = run_installer(&path) {
                set_state("failed", &e);
                changed();
            }
            // On success the installer closes this app and starts the new version.
        }
        Err(e) => {
            tracing::warn!("update failed: {e}");
            set_state("failed", &e);
            changed();
        }
    }
}

fn fetch_verified(u: &Update) -> Result<PathBuf, String> {
    let name = u.setup.rsplit('/').next().unwrap_or("Iruist-Setup.exe").to_string();
    let sums_url = u.sums.as_deref().ok_or("The release has no checksum file")?;
    let sums = curl(&["--max-time", "30", sums_url]).ok_or("Could not download the checksum file")?;
    let sums = String::from_utf8_lossy(&sums);
    let want = sums
        .lines()
        .find_map(|l| {
            let mut it = l.split_whitespace();
            let (h, f) = (it.next()?, it.next()?);
            (f.trim_start_matches('*') == name).then(|| h.to_ascii_lowercase())
        })
        .ok_or("The checksum file does not list the installer")?;

    let path = std::env::temp_dir().join(&name);
    let _ = std::fs::remove_file(&path);
    let p = path.to_string_lossy().to_string();
    curl(&["--max-time", "900", "-o", &p, &u.setup]).ok_or("Download failed. Check the internet connection")?;
    let got = sha256_file(&path).ok_or("Could not read the download")?;
    if got != want {
        let _ = std::fs::remove_file(&path);
        return Err("The download is damaged (checksum mismatch)".into());
    }
    tracing::info!("update: {name} downloaded and verified");
    Ok(path)
}

#[cfg(windows)]
fn run_installer(path: &Path) -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, w};
    // Silent install with a progress window; the installer closes Iruist and starts it again.
    let args = HSTRING::from("/SILENT /SUPPRESSMSGBOXES /NORESTART");
    let r = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(path.as_os_str()), &args, None, SW_SHOWNORMAL) };
    if (r.0 as isize) <= 32 {
        return Err("The installer did not start (administrator permission refused?)".into());
    }
    tracing::info!("update: installer started");
    Ok(())
}

/// apt installs the package (one password prompt from the desktop's polkit agent), then
/// the new version starts and this one exits.
#[cfg(target_os = "linux")]
fn run_installer(path: &Path) -> Result<(), String> {
    let status = Command::new("pkexec")
        .args(["apt-get", "install", "-y"])
        .arg(path)
        .status()
        .map_err(|_| "pkexec is missing: install the package by hand".to_string())?;
    if !status.success() {
        return Err("The update was not installed (password prompt cancelled?)".into());
    }
    tracing::info!("update: package installed, restarting");
    let _ = Command::new("sh").args(["-c", "sleep 1; exec /usr/bin/iruist"]).spawn();
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Network test against the real latest release: cargo test update -- --ignored
    #[test]
    #[ignore]
    fn download_and_verify_latest() {
        assert_eq!(check_from("0.0.1"), Some(true));
        let u = FOUND.lock().unwrap().clone().unwrap();
        let path = fetch_verified(&u).expect("download and checksum");
        assert!(std::fs::metadata(&path).unwrap().len() > 1_000_000);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn versions() {
        assert!(newer("v0.1.1", "0.1.0"));
        assert!(newer("0.2.0", "0.1.9"));
        assert!(newer("1.0.0", "0.10.0"));
        assert!(newer("0.10.0", "0.9.0"));
        assert!(!newer("v0.1.0", "0.1.0"));
        assert!(!newer("0.0.9", "0.1.0"));
    }
}
