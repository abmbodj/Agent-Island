//! Windows process isolation and process-tree termination.
use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_SUSPENDED: u32 = 0x0000_0004;

#[repr(C)]
struct ThreadEntry {
    size: u32,
    usage: u32,
    thread_id: u32,
    owner_pid: u32,
    base_priority: i32,
    delta_priority: i32,
    flags: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> *mut c_void;
    fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
    fn TerminateJobObject(job: *mut c_void, exit_code: u32) -> i32;
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut c_void;
    fn Thread32First(snapshot: *mut c_void, entry: *mut ThreadEntry) -> i32;
    fn Thread32Next(snapshot: *mut c_void, entry: *mut ThreadEntry) -> i32;
    fn OpenThread(access: u32, inherit: i32, thread_id: u32) -> *mut c_void;
    fn GetProcessIdOfThread(thread: *mut c_void) -> u32;
    fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
    fn ResumeThread(thread: *mut c_void) -> u32;
}

pub(crate) struct Group(OwnedHandle);

pub(crate) fn spawn(command: &mut Command, io: super::ProcessIo) -> io::Result<(Child, Group)> {
    let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if job.is_null() { return Err(io::Error::last_os_error()); }
    let group = Group(unsafe { OwnedHandle::from_raw_handle(job) });
    // Suspend the initial thread until the process belongs to the job, so no
    // descendant can start in the gap between creation and assignment.
    io.apply(command);
    command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
    let mut child = command.spawn()?;
    let ready = if unsafe { AssignProcessToJobObject(group.0.as_raw_handle(), child.as_raw_handle()) } == 0 {
        Err(io::Error::last_os_error())
    } else {
        resume_initial_thread(child.id(), child.as_raw_handle())
    };
    if let Err(error) = ready {
        let _ = group.terminate(true);
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    Ok((child, group))
}

pub(crate) struct Probe(Group);

pub(crate) fn spawn_probe(command: &mut Command, io: super::ProcessIo) -> io::Result<(Child, Probe)> {
    let (child, group) = spawn(command, io)?;
    Ok((child, Probe(group)))
}

impl Probe {
    pub(crate) fn stop(&self, child: &mut Child) -> io::Result<()> {
        let result = self.0.terminate(true);
        let _ = child.kill();
        let _ = child.wait();
        result
    }
}

fn resume_initial_thread(pid: u32, process: *mut c_void) -> io::Result<()> {
    // Stable Rust does not expose Child's main-thread handle. A suspended new
    // process has one thread, which can be found in a Toolhelp thread snapshot.
    let raw = unsafe { CreateToolhelp32Snapshot(0x0000_0004, 0) }; // TH32CS_SNAPTHREAD
    if raw as isize == -1 { return Err(io::Error::last_os_error()); }
    let snapshot = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut entry = ThreadEntry { size: std::mem::size_of::<ThreadEntry>() as u32,
        usage: 0, thread_id: 0, owner_pid: 0, base_priority: 0, delta_priority: 0, flags: 0 };
    let mut found = unsafe { Thread32First(snapshot.as_raw_handle(), &mut entry) } != 0;
    if !found { return Err(io::Error::last_os_error()); }
    let mut initial = None;
    while found {
        if entry.owner_pid == pid {
            if initial.replace(entry.thread_id).is_some() {
                return Err(io::Error::other("multiple threads found in suspended process"));
            }
        }
        entry.size = std::mem::size_of::<ThreadEntry>() as u32;
        found = unsafe { Thread32Next(snapshot.as_raw_handle(), &mut entry) } != 0;
    }
    let end = io::Error::last_os_error();
    if end.raw_os_error() != Some(18) { return Err(end); } // ERROR_NO_MORE_FILES
    let id = initial.ok_or_else(|| io::Error::other("initial thread not found"))?;
    let raw = unsafe { OpenThread(0x0802, 0, id) }; // THREAD_QUERY_LIMITED_INFORMATION | THREAD_SUSPEND_RESUME
    if raw.is_null() { return Err(io::Error::last_os_error()); }
    let thread = unsafe { OwnedHandle::from_raw_handle(raw) };
    // The child process handle remains open, preventing its PID from being reused.
    // Check the opened thread's owner so a recycled thread ID cannot affect another process.
    if unsafe { GetProcessIdOfThread(thread.as_raw_handle()) } != pid
        || unsafe { WaitForSingleObject(process, 0) } != 258 { // WAIT_TIMEOUT: process still alive
        return Err(io::Error::other("initial thread or process changed before resume"));
    }
    let count = unsafe { ResumeThread(thread.as_raw_handle()) };
    if count == 1 { Ok(()) } else if count == u32::MAX {
        Err(io::Error::last_os_error())
    } else {
        Err(io::Error::other("unexpected initial thread suspend count"))
    }
}

impl Group {
    pub(crate) fn terminate(&self, _force: bool) -> io::Result<()> {
        if unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) } == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
}

pub(crate) fn check_executable(path: &Path) -> Result<(), String> {
    if !std::fs::metadata(path).map_err(|e| e.to_string())?.is_file() {
        return Err(format!("{} is not executable.", path.display()));
    }
    Ok(())
}
