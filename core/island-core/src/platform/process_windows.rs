//! Windows process isolation and process-tree termination.
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub(crate) fn isolate(command: &mut Command) {
    command.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
}

pub(crate) fn terminate(pid: i32, _force: bool) {
    // A GUI process has no console on which to send CTRL_BREAK. taskkill /T ends
    // the tree; /F is necessary for console children without a shared console.
    let Some(root) = std::env::var_os("SystemRoot") else { return };
    let taskkill = Path::new(&root).join("System32").join("taskkill.exe");
    let _ = Command::new(taskkill)
        .args(["/PID", &(pid as u32).to_string(), "/T", "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .status();
}

pub(crate) fn check_executable(path: &Path) -> Result<(), String> {
    if !std::fs::metadata(path).map_err(|e| e.to_string())?.is_file() {
        return Err(format!("{} is not executable.", path.display()));
    }
    Ok(())
}
