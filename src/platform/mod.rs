//! One thin native window per operating system. Each module exposes `run`,
//! which owns the event loop until the window is closed.

#[cfg(target_os = "linux")]
#[path = "x11/mod.rs"]
mod os;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod os;
#[cfg(windows)]
#[path = "windows.rs"]
mod os;

use crate::ui::App;

/// Shows the window and blocks until the user closes it.
pub fn run(app: App) -> Result<(), String> {
    os::run(app)
}

/// Reports a fatal error where the user can see it.
pub fn fail(message: &str) {
    eprintln!("bytewatch: {message}");
    #[cfg(windows)]
    os::message_box(message);
}

/// Applies process-wide security settings. Call this early in `main`.
pub fn harden() {
    #[cfg(windows)]
    os::load_libraries_from_system_only();
}

/// Makes terminal output visible. Windows detaches graphical programs from the
/// terminal they were started from; elsewhere there is nothing to do.
pub fn attach_console() {
    #[cfg(windows)]
    os::attach_console();
}
