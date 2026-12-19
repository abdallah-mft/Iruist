use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// Helper programs need nothing special on Linux.
pub fn quiet(cmd: &mut Command) -> &mut Command {
    cmd
}

/// Starts a helper that the kernel ends when this app exits, even when it crashes.
pub fn spawn_tied(cmd: &mut Command) -> std::io::Result<Child> {
    // SAFETY: prctl is async-signal-safe and touches only the child's own state.
    unsafe {
        cmd.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
    cmd.spawn()
}

/// Opens a link or a folder with the desktop's default application.
fn xdg_open(target: &str) {
    let _ = Command::new("xdg-open").arg(target).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
}

pub fn open_url(url: &str) {
    xdg_open(url);
}

/// The file manager in the file's folder (selecting one file is not portable).
pub fn reveal(path: &Path) {
    if let Some(dir) = path.parent() {
        xdg_open(&dir.to_string_lossy());
    }
}

/// "Ubuntu 24.04.1 LTS, Linux 6.8.0-51-generic"
pub fn version() -> String {
    let os = std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim_matches('"').to_string()))
        })
        .unwrap_or_else(|| "Linux".into());
    let kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    format!("{os}, Linux {}", kernel.trim())
}

/// Says why the app could not start: a dialog when the desktop has a dialog tool,
/// otherwise the terminal (the message is in the log either way).
pub fn fatal(text: &str) {
    eprintln!("{text}");
    for (tool, args) in [("zenity", &["--error", "--title=Iruist", "--text"][..]), ("kdialog", &["--title", "Iruist", "--error"][..])] {
        if Command::new(tool).args(args).arg(text).stderr(Stdio::null()).status().is_ok() {
            return;
        }
    }
}

/// ~/.config/autostart/iruist.desktop: the desktop starts Iruist in the tray at login.
fn autostart_file() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("autostart").join("iruist.desktop"))
}

pub fn set_autostart(on: bool) {
    let Some(file) = autostart_file() else { return };
    if !on {
        let _ = std::fs::remove_file(file);
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=Iruist\nComment=Phone as a webcam\n\
         Exec=\"{}\" --tray\nIcon=iruist\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
        exe.display()
    );
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(file, entry);
}

pub fn autostart_on() -> bool {
    autostart_file().is_some_and(|f| f.exists())
}
