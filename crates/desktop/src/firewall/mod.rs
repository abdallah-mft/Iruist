//! Can phones on this network reach the PC? `last`, `refresh` and `fix` on every platform.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use self::windows::*;

/// Linux desktops ship with the firewall off or managed by the package's install script
/// (it opens the phone port in ufw or firewalld), so there is nothing to check at run time.
#[cfg(target_os = "linux")]
mod none {
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub struct State {
        pub blocked: Option<bool>,
        pub public: bool,
    }

    const UNKNOWN: State = State { blocked: None, public: false };

    pub fn last() -> State {
        UNKNOWN
    }

    pub fn refresh() -> State {
        UNKNOWN
    }

    pub fn fix() -> State {
        UNKNOWN
    }
}
#[cfg(target_os = "linux")]
pub use none::*;
