#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    if let Err(error) = island_windows::native::run() {
        island_windows::native::error(&error);
    }
}

#[cfg(not(windows))]
fn main() {}
