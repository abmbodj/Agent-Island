use super::Exit;
use std::collections::HashMap;
use std::ffi::c_void;
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, GetLastError, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, TerminateJobObject};
use windows_sys::Win32::System::Threading::{
    INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, RegisterWaitForSingleObject, TerminateProcess,
    UnregisterWaitEx, WT_EXECUTEONLYONCE,
};

pub const THIS_COMPUTER: &str = "this PC";

/// The inherited PATH in `tool_dirs` already holds the system folders.
pub const SYSTEM_DIRS: &[&str] = &[];

/// Hook commands are run by Git Bash or cmd, whichever the agent uses.
pub const HOOK_SHELL: crate::installer::Shell = crate::installer::Shell::Cmd;
/// The hook's file name in `<support>\bin`.
pub const HOOK_FILE: &str = "island-hook.exe";

pub fn home_dir() -> PathBuf {
    env_dir("USERPROFILE").unwrap_or_default()
}

/// A running executable can't be overwritten but can be renamed, so an in-use hook is moved aside first,
/// under a name of its own: an earlier copy may still be running (an approval hook waits for hours).
/// Copies set aside before are removed once nothing runs them.
pub fn replace_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    replace_aside(from, to)
}

/// A running executable can't be overwritten, but it can be renamed: move it aside under a unique name,
/// put the new file in place, then remove the leftovers of earlier replaces that are no longer running.
fn replace_aside(from: &Path, to: &Path) -> std::io::Result<()> {
    let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let aside = to.with_file_name(format!("{name}.{}-{stamp}.old", std::process::id()));
    std::fs::rename(to, &aside)?;
    std::fs::rename(from, to)?;
    if let Some(dir) = to.parent().and_then(|d| std::fs::read_dir(d).ok()) {
        for e in dir.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with(&format!("{name}.")) && n.ends_with(".old") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    Ok(())
}

/// Without it every child of a windowless app opens a console window.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn random_bytes(bytes: &mut [u8]) -> bool {
    use windows_sys::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
    unsafe { BCryptGenRandom(std::ptr::null_mut(), bytes.as_mut_ptr(), bytes.len() as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) == 0 }
}

pub fn command(bin: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(bin);
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

/// The child and everything it starts, held in a Job Object so Stop reaches the whole tree. The child is
/// assigned right after it starts; anything it spawns in the microseconds before that escapes the job.
pub struct ProcessGroup {
    job: HANDLE,
    assigned: bool,
    pid: u32,
}

// The job handle is owned by this value and Win32 handles may be used from any thread.
unsafe impl Send for ProcessGroup {}
unsafe impl Sync for ProcessGroup {}

pub fn spawn_group(command: &mut Command) -> std::io::Result<(Child, ProcessGroup)> {
    let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if job.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    let child = match command.creation_flags(CREATE_NO_WINDOW).spawn() {
        Ok(child) => child,
        Err(e) => {
            unsafe { CloseHandle(job) };
            return Err(e);
        }
    };
    let assigned = unsafe { AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE) } != 0;
    let group = ProcessGroup { job, assigned, pid: child.id() };
    Ok((child, group))
}

impl ProcessGroup {
    /// Windows has no polite stop for a windowless process tree, so this ends it like `kill`.
    pub fn terminate(&self) {
        self.kill();
    }

    pub fn kill(&self) {
        if self.assigned {
            unsafe { TerminateJobObject(self.job, 1) };
            return;
        }
        let process = unsafe { OpenProcess(PROCESS_TERMINATE, 0, self.pid) };
        if !process.is_null() {
            unsafe {
                TerminateProcess(process, 1);
                CloseHandle(process);
            }
        }
    }
}

impl Drop for ProcessGroup {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.job) };
    }
}

pub fn is_executable(path: &Path) -> std::io::Result<bool> {
    let meta = std::fs::metadata(path)?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    Ok(meta.is_file() && matches!(ext.as_str(), "exe" | "cmd" | "bat" | "com"))
}

pub fn make_executable(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

/// No-op: the Windows app puts the socket in `%LOCALAPPDATA%\AgentIsland`, whose inherited ACL admits only
/// this user, SYSTEM and administrators.
pub fn restrict_to_user(_path: &Path) {}

/// `std` doesn't expose the file index on Windows; creation and write times change when the file is replaced.
pub fn file_identity(meta: &std::fs::Metadata) -> (u64, u64) {
    (meta.creation_time(), meta.last_write_time())
}

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn roaming(home: &Path) -> PathBuf {
    env_dir("APPDATA").unwrap_or_else(|| home.join("AppData\\Roaming"))
}

pub fn claude_desktop_sessions(home: &Path) -> PathBuf {
    roaming(home).join("Claude\\claude-code-sessions")
}

/// The agents' own install folders first (the native Claude installer, npm), then the user's PATH, then
/// the default Git and GitHub CLI folders for an app started before PATH was updated.
pub fn tool_dirs(home: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![home.join(".local\\bin"), roaming(home).join("npm")];
    dirs.extend(std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).unwrap_or_default());
    let programs = env_dir("ProgramFiles").unwrap_or_else(|| PathBuf::from("C:\\Program Files"));
    dirs.extend([programs.join("Git\\cmd"), programs.join("GitHub CLI")]);
    let mut seen = std::collections::HashSet::new();
    dirs.retain(|d| !d.as_os_str().is_empty() && seen.insert(d.to_string_lossy().to_lowercase()));
    dirs
}

/// The files in `dir` that would run as `name`, native executables before script shims.
pub fn tool_candidates(dir: &Path, name: &str) -> Vec<PathBuf> {
    ["exe", "cmd", "bat", "com"].iter().map(|ext| dir.join(format!("{name}.{ext}"))).collect()
}

pub fn codex_installs(home: &Path) -> Vec<PathBuf> {
    vec![home.join(".local\\bin\\codex.exe"), roaming(home).join("npm\\codex.cmd")]
}

/// The tool's own folder first, then the PATH the app started with.
pub fn search_path(bin: &Path) -> std::ffi::OsString {
    let inherited = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).unwrap_or_default();
    std::env::join_paths(bin.parent().map(Path::to_path_buf).into_iter().chain(inherited)).unwrap_or_default()
}

struct Waiter {
    pid: i32,
    tx: Sender<Exit>,
}

struct Wait {
    process: HANDLE,
    wait: HANDLE,
    waiter: *mut Waiter,
}

// Owned handles and a boxed context freed only after the wait is unregistered.
unsafe impl Send for Wait {}

impl Wait {
    fn release(self) {
        unsafe {
            UnregisterWaitEx(self.wait, INVALID_HANDLE_VALUE);
            CloseHandle(self.process);
            drop(Box::from_raw(self.waiter));
        }
    }
}

unsafe extern "system" fn exited(context: *mut c_void, _timed_out: bool) {
    let waiter = unsafe { &*(context as *const Waiter) };
    let _ = waiter.tx.send(Exit::Process(waiter.pid));
}

/// Process exits through the thread pool's registered waits: no polling.
pub struct ExitWatcher {
    tx: Sender<Exit>,
    rx: Mutex<Receiver<Exit>>,
    /// `None` once closed: later watches register nothing.
    waits: Mutex<Option<HashMap<i32, Wait>>>,
}

impl ExitWatcher {
    pub fn new() -> std::io::Result<ExitWatcher> {
        let (tx, rx) = channel();
        Ok(ExitWatcher { tx, rx: Mutex::new(rx), waits: Mutex::new(Some(HashMap::new())) })
    }

    /// Register for the process's exit. Returns false only if it has already exited. A process we may not
    /// open (another user's) is kept, as on macOS when kqueue refuses it.
    pub fn watch(&self, pid: i32) -> bool {
        let mut waits = self.waits.lock().unwrap_or_else(|e| e.into_inner());
        let Some(waits) = waits.as_mut() else { return true };
        if waits.contains_key(&pid) {
            return true;
        }
        let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid as u32) };
        if process.is_null() {
            return unsafe { GetLastError() } != ERROR_INVALID_PARAMETER;
        }
        let waiter = Box::into_raw(Box::new(Waiter { pid, tx: self.tx.clone() }));
        let mut wait: HANDLE = std::ptr::null_mut();
        let ok = unsafe { RegisterWaitForSingleObject(&mut wait, process, Some(exited), waiter as *const c_void, INFINITE, WT_EXECUTEONLYONCE) };
        if ok == 0 {
            unsafe {
                CloseHandle(process);
                drop(Box::from_raw(waiter));
            }
            return true;
        }
        waits.insert(pid, Wait { process, wait, waiter });
        true
    }

    /// Block until a watched process exits or `wake` is called.
    pub fn wait(&self) -> Exit {
        let exit = self.rx.lock().unwrap_or_else(|e| e.into_inner()).recv().unwrap_or(Exit::Woken);
        if let Exit::Process(pid) = exit {
            if let Some(w) = self.waits.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|w| w.remove(&pid)) {
                w.release();
            }
        }
        exit
    }

    pub fn wake(&self) {
        let _ = self.tx.send(Exit::Woken);
    }

    /// Stop watching: every registered wait is released now, and later watches register nothing.
    pub fn close(&self) {
        let waits = self.waits.lock().unwrap_or_else(|e| e.into_inner()).take();
        for (_, w) in waits.into_iter().flatten() {
            w.release();
        }
    }
}

impl Drop for ExitWatcher {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn sleeper(seconds: u32) -> Command {
        let mut c = command("cmd.exe");
        c.args(["/C", &format!("ping -n {} 127.0.0.1 >NUL", seconds + 1)]);
        c
    }

    #[test]
    fn killing_a_group_ends_its_child() {
        let (mut child, group) = spawn_group(&mut sleeper(60)).unwrap();
        group.kill();
        let end = Instant::now() + Duration::from_secs(10);
        while child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < end, "the child outlived its group");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn the_watcher_reports_an_exit_and_a_wake() {
        let watcher = ExitWatcher::new().unwrap();
        let (mut child, _group) = spawn_group(&mut sleeper(1)).unwrap();
        let pid = child.id() as i32;
        assert!(watcher.watch(pid));
        assert!(matches!(watcher.wait(), Exit::Process(p) if p == pid));
        let _ = child.wait();
        watcher.wake();
        assert!(matches!(watcher.wait(), Exit::Woken));
    }

    #[test]
    fn a_missing_process_counts_as_exited() {
        assert!(!ExitWatcher::new().unwrap().watch(-8));
    }

    #[test]
    fn random_bytes_are_filled() {
        let mut bytes = [0u8; 32];
        assert!(random_bytes(&mut bytes));
        assert!(bytes.iter().any(|b| *b != 0));
    }

    #[test]
    fn tools_prefer_executables_to_shims() {
        let c = tool_candidates(Path::new("C:\\bin"), "codex");
        assert_eq!(c[0], Path::new("C:\\bin\\codex.exe"));
        assert_eq!(c[1], Path::new("C:\\bin\\codex.cmd"));
    }

    #[test]
    fn a_running_file_is_replaced_twice() {
        let dir = std::env::temp_dir().join(format!("island-replace-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let to = dir.join("tool.exe");
        std::fs::write(&to, "v1").unwrap();
        // A running image is open for read and delete sharing only. Whether a plain rename may replace such
        // a file depends on the Windows build, so this drives the move-aside path directly.
        use std::os::windows::fs::OpenOptionsExt;
        let hold = |p: &Path| std::fs::OpenOptions::new().read(true).share_mode(1 | 4).open(p).unwrap();
        let mut held = vec![hold(&to)];
        for v in ["v2", "v3"] {
            let from = dir.join("tool.new");
            std::fs::write(&from, v).unwrap();
            replace_aside(&from, &to).unwrap();
            assert_eq!(std::fs::read_to_string(&to).unwrap(), v);
            held.push(hold(&to));
        }
        drop(held);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn paths_follow_the_profile_folders() {
        let home = Path::new("C:\\Users\\me");
        let roaming = env_dir("APPDATA").unwrap_or_else(|| home.join("AppData\\Roaming"));
        assert_eq!(claude_desktop_sessions(home), roaming.join("Claude\\claude-code-sessions"));
        let dirs = tool_dirs(home);
        assert_eq!(dirs[0], home.join(".local\\bin"));
        assert_eq!(dirs[1], roaming.join("npm"));
        assert!(dirs.iter().any(|d| d.ends_with("Git\\cmd")));
        let lower: std::collections::HashSet<String> = dirs.iter().map(|d| d.to_string_lossy().to_lowercase()).collect();
        assert_eq!(lower.len(), dirs.len(), "no folder is searched twice");
        assert_eq!(codex_installs(home)[1], roaming.join("npm\\codex.cmd"));
    }
}
