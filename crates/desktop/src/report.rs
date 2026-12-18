//! "Report a problem": opens a GitHub issue filled in with the version, Windows build and
//! the end of the log. Addresses, the PC name and the user name are masked first, and the
//! user still reviews everything on GitHub before sending it.

use std::os::windows::process::CommandExt;
use std::process::Command;

const NEW_ISSUE: &str = "https://github.com/abdallah-mft/Iruist/issues/new";
const NO_WINDOW: u32 = 0x0800_0000;
/// Browsers and GitHub cut very long links: keep the log part small.
const LOG_BUDGET: usize = 3500;

fn windows_version() -> String {
    Command::new("cmd")
        .args(["/c", "ver"])
        .creation_flags(NO_WINDOW)
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".into())
}

/// Replace IPv4 addresses with x.x.x.x.
fn mask_ips(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'.')) {
            // Try to read four dot-separated numbers of 1-3 digits.
            let mut j = i;
            let mut parts = 0;
            loop {
                let start = j;
                while j < b.len() && b[j].is_ascii_digit() && j - start < 3 {
                    j += 1;
                }
                if j == start {
                    break;
                }
                parts += 1;
                if parts == 4 || j >= b.len() || b[j] != b'.' || !b.get(j + 1).is_some_and(u8::is_ascii_digit) {
                    break;
                }
                j += 1;
            }
            let more = b.get(j).is_some_and(u8::is_ascii_digit)
                || (b.get(j) == Some(&b'.') && b.get(j + 1).is_some_and(u8::is_ascii_digit));
            if parts == 4 && !more {
                out.push_str("x.x.x.x");
                i = j;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn redact(s: &str) -> String {
    let mut s = mask_ips(s);
    if let Some(pc) = hostname::get().ok().and_then(|h| h.into_string().ok()).filter(|h| h.len() > 2) {
        s = s.replace(&pc, "<pc>");
    }
    if let Some(user) = std::env::var("USERNAME").ok().filter(|u| u.len() > 2) {
        s = s.replace(&user, "<user>");
    }
    s
}

fn log_tail() -> String {
    let text = std::fs::read(crate::data_dir().join("iruist.log")).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let mut lines: Vec<&str> = Vec::new();
    let mut size = 0;
    for l in text.lines().rev() {
        if size + l.len() + 1 > LOG_BUDGET {
            break;
        }
        size += l.len() + 1;
        lines.push(l);
    }
    lines.reverse();
    redact(&lines.join("\n"))
}

pub fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn issue_url() -> String {
    let body = format!(
        "**What happened**\n\n\n**What you expected**\n\n\n**Steps to reproduce**\n1. \n\n\
         **Phone model and Android version**\n\n\n\
         ---\nIruist {}\n{}\n\n\
         <details><summary>End of the log (addresses and names masked, check before sending)</summary>\n\n```\n{}\n```\n</details>\n",
        env!("CARGO_PKG_VERSION"),
        windows_version(),
        log_tail(),
    );
    format!("{NEW_ISSUE}?labels=bug&body={}", encode(&body))
}

/// Open the pre-filled issue in the default browser.
pub fn open() {
    let url = issue_url();
    tracing::info!("report: opening a GitHub issue ({} chars)", url.len());
    let _ = Command::new("rundll32.exe").args(["url.dll,FileProtocolHandler", &url]).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_addresses_only() {
        assert_eq!(mask_ips("wss://192.168.1.23:47824/ ok"), "wss://x.x.x.x:47824/ ok");
        assert_eq!(mask_ips("v0.1.2 at 10.0.0.5"), "v0.1.2 at x.x.x.x");
        assert_eq!(mask_ips("1920x1080 30.0 fps 11.8 Mb/s"), "1920x1080 30.0 fps 11.8 Mb/s");
        assert_eq!(mask_ips("1.2.3.4.5"), "1.2.3.4.5");
    }

    /// Prints what would be sent from this PC's real log: cargo test report -- --ignored --nocapture
    #[test]
    #[ignore]
    fn show_report() {
        println!("{}\nURL length {}", log_tail(), issue_url().len());
    }

    #[test]
    fn encodes_query() {
        assert_eq!(encode("a b\n#"), "a%20b%0A%23");
    }
}
