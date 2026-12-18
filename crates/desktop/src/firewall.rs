//! Can phones on this network reach us through Windows Firewall?
//!
//! The usual reason a phone cannot find the PC: the Wi-Fi is a "Public" network for
//! Windows and inbound connections are blocked there, or the Windows prompt added a
//! block rule when only one network type was ticked. A block rule wins over any allow.
//! `check` reads the firewall the way Windows applies it; `fix` asks for admin once and
//! replaces every rule for this exe with one allow rule for all network types. That is
//! safe here: the only port open to the network is the TLS one, which needs pairing.

use std::sync::Mutex;

use windows::Win32::NetworkManagement::WindowsFirewall::{
    INetFwPolicy2, INetFwRule, NET_FW_ACTION_BLOCK, NET_FW_PROFILE_TYPE2, NET_FW_PROFILE2_DOMAIN, NET_FW_PROFILE2_PRIVATE,
    NET_FW_PROFILE2_PUBLIC, NET_FW_RULE_DIR_IN, NetFwPolicy2,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, IDispatch};
use windows::Win32::System::Ole::IEnumVARIANT;
use windows::Win32::System::Variant::VARIANT;
use windows::core::Interface;

/// "open", "blocked" or "unknown", plus whether the current network is Public.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct State {
    pub blocked: Option<bool>,
    pub public: bool,
}

static LAST: Mutex<State> = Mutex::new(State { blocked: None, public: false });

pub fn last() -> State {
    *LAST.lock().unwrap()
}

/// Read the firewall now and remember the answer for `last`. Blocking (COM), so call
/// it from a worker thread.
pub fn refresh() -> State {
    let s = match check() {
        Ok(s) => s,
        Err(e) => {
            tracing::debug!("firewall check failed: {e}");
            State { blocked: None, public: false }
        }
    };
    let mut last = LAST.lock().unwrap();
    if *last != s {
        tracing::info!("firewall: blocked={:?} public network={}", s.blocked, s.public);
    }
    *last = s;
    s
}

struct Rule {
    block: bool,
    profiles: i32,
}

fn check() -> windows::core::Result<State> {
    check_for(&std::env::current_exe().map(|p| p.to_string_lossy().to_lowercase()).unwrap_or_default())
}

fn check_for(exe: &str) -> windows::core::Result<State> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let pol: INetFwPolicy2 = CoCreateInstance(&NetFwPolicy2, None, CLSCTX_INPROC_SERVER)?;
        let current = pol.CurrentProfileTypes()?;

        let mut ours = Vec::new();
        let rules = pol.Rules()?;
        let list: IEnumVARIANT = rules._NewEnum()?.cast()?;
        loop {
            let mut v = [VARIANT::default()];
            let mut n = 0u32;
            if list.Next(&mut v, &mut n).is_err() || n == 0 {
                break;
            }
            let Ok(d) = IDispatch::try_from(&v[0]) else { continue };
            let Ok(r) = d.cast::<INetFwRule>() else { continue };
            let app = r.ApplicationName().map(|b| b.to_string().to_lowercase()).unwrap_or_default();
            if app != *exe || !r.Enabled()?.as_bool() || r.Direction()? != NET_FW_RULE_DIR_IN {
                continue;
            }
            // Any protocol (256) or TCP (6): what the phone connection needs.
            let proto = r.Protocol()?;
            if proto != 256 && proto != 6 {
                continue;
            }
            ours.push(Rule { block: r.Action()? == NET_FW_ACTION_BLOCK, profiles: r.Profiles()? });
        }

        tracing::debug!("firewall: profiles {current:#x}, {} rules for this exe", ours.len());
        let mut blocked = false;
        for p in [NET_FW_PROFILE2_DOMAIN, NET_FW_PROFILE2_PRIVATE, NET_FW_PROFILE2_PUBLIC] {
            if current & p.0 == 0 {
                continue;
            }
            if blocked_on(&pol, p, &ours)? {
                blocked = true;
            }
        }
        Ok(State { blocked: Some(blocked), public: current & NET_FW_PROFILE2_PUBLIC.0 != 0 })
    }
}

unsafe fn blocked_on(pol: &INetFwPolicy2, p: NET_FW_PROFILE_TYPE2, ours: &[Rule]) -> windows::core::Result<bool> {
    unsafe {
        if !pol.get_FirewallEnabled(p)?.as_bool() {
            return Ok(false);
        }
        if pol.get_BlockAllInboundTraffic(p)?.as_bool() {
            return Ok(true);
        }
        let here: Vec<&Rule> = ours.iter().filter(|r| r.profiles & p.0 != 0).collect();
        if here.iter().any(|r| r.block) {
            return Ok(true);
        }
        if !here.is_empty() {
            return Ok(false);
        }
        Ok(pol.get_DefaultInboundAction(p)? == NET_FW_ACTION_BLOCK)
    }
}

/// One admin prompt: drop every rule for this exe (including block rules the Windows
/// prompt made) and allow it on every network type. Waits for it, then checks again.
pub fn fix() -> State {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
    use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    use windows::core::{HSTRING, PCWSTR, w};

    let Ok(exe) = std::env::current_exe() else { return refresh() };
    let exe = exe.display().to_string();
    let cmd = format!(
        "/s /c \"netsh advfirewall firewall delete rule name=all program=\"{exe}\" & \
         netsh advfirewall firewall add rule name=\"Iruist\" dir=in action=allow program=\"{exe}\" profile=any\""
    );
    let params = HSTRING::from(cmd);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: w!("cmd.exe"),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        if ShellExecuteExW(&mut info).is_ok() && !info.hProcess.is_invalid() {
            WaitForSingleObject(info.hProcess, INFINITE);
            let _ = CloseHandle(info.hProcess);
            tracing::info!("firewall: rules for {exe} replaced");
        } else {
            tracing::info!("firewall: fix cancelled");
        }
    }
    refresh()
}

#[cfg(test)]
mod tests {
    /// Reads this machine's firewall; prints rather than asserts (it depends on the PC).
    #[test]
    #[ignore]
    fn show_state() {
        for exe in [r"c:\program files\iruist\iruist.exe", r"c:\nowhere\iruist.exe"] {
            println!("{exe}: {:?}", super::check_for(exe));
        }
    }
}
