//! Small operating-system services the rest of the app uses without caring which OS it is:
//! opening links, showing a file, starting at login, a last-resort error box, and helper
//! processes that end with the app.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use self::windows::*;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;

/// The signed-in user's login name, masked out of bug reports.
pub fn user_name() -> Option<String> {
    std::env::var(if cfg!(windows) { "USERNAME" } else { "USER" }).ok()
}
