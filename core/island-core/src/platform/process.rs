//! Process operations that differ between operating systems.
use std::os::unix::{fs::PermissionsExt, process::CommandExt};
use std::path::Path;
use std::process::Command;

pub(crate) fn isolate(command: &mut Command) {
    command.process_group(0);
}

pub(crate) fn terminate(pid: i32, force: bool) {
    let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
    unsafe { libc::kill(-pid, signal) };
}

pub(crate) fn check_executable(path: &Path) -> Result<(), String> {
    if std::fs::metadata(path).map_err(|e| e.to_string())?.permissions().mode() & 0o111 == 0 {
        return Err(format!("{} is not executable.", path.display()));
    }
    Ok(())
}
