//! Everything in the core that differs between macOS and Windows. Feature code calls these and never
//! branches on the operating system itself; each system's half lives in its own file.
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod imp;
#[cfg(windows)]
#[path = "windows.rs"]
mod imp;

pub use imp::{
    ExitWatcher, HOOK_FILE, HOOK_SHELL, SYSTEM_DIRS, ProcessGroup, THIS_COMPUTER, claude_desktop_sessions, codex_installs, command, file_identity,
    is_executable, make_executable, random_bytes, replace_file, restrict_to_user, search_path, spawn_group, tool_candidates,
    tool_dirs, home_dir,
};
pub use island_ipc::{Listener, Stream};

/// What `ExitWatcher::wait` returns.
pub enum Exit {
    /// A watched process ended.
    Process(i32),
    /// `ExitWatcher::wake` was called.
    Woken,
}
