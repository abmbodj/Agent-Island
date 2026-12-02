//! Process operations that differ between operating systems.
use std::os::unix::{fs::PermissionsExt, process::CommandExt};
use std::path::Path;
use std::process::{Child, Command};

pub(crate) fn spawn(command: &mut Command, io: super::ProcessIo) -> std::io::Result<(Child, Group)> {
    io.apply(command);
    command.process_group(0);
    let child = command.spawn()?;
    let group = Group(child.id() as i32);
    Ok((child, group))
}

pub(crate) struct Probe;

pub(crate) fn spawn_probe(command: &mut Command, io: super::ProcessIo) -> std::io::Result<(Child, Probe)> {
    io.apply(command);
    Ok((command.spawn()?, Probe))
}

impl Probe {
    pub(crate) fn stop(&self, child: &mut Child) -> std::io::Result<()> {
        let _ = child.kill();
        let _ = child.wait();
        Ok(())
    }
}

pub(crate) struct Group(i32);

impl Group {
    pub(crate) fn terminate(&self, force: bool) -> std::io::Result<()> {
        let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
        if unsafe { libc::kill(-self.0, signal) } == 0 { return Ok(()); }
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ESRCH) { Ok(()) } else { Err(error) }
    }
}

pub(crate) fn check_executable(path: &Path) -> Result<(), String> {
    if std::fs::metadata(path).map_err(|e| e.to_string())?.permissions().mode() & 0o111 == 0 {
        return Err(format!("{} is not executable.", path.display()));
    }
    Ok(())
}
