// No console window behind the tray app.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    island_windows::win::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("agent-island is the Windows app; on macOS, build macos/ instead.");
}
