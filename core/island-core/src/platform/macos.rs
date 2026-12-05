use super::Exit;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

pub const THIS_COMPUTER: &str = "this Mac";

/// Where the system's own tools live, appended to a child's PATH.
pub const SYSTEM_DIRS: &[&str] = &["/usr/bin", "/bin", "/usr/sbin", "/sbin"];

/// Hook commands are run by `sh`.
pub const HOOK_SHELL: crate::installer::Shell = crate::installer::Shell::Posix;
/// The hook's file name in `<support>/bin`.
pub const HOOK_FILE: &str = "island-hook";

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

pub fn replace_file(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::rename(from, to)
}

pub fn random_bytes(bytes: &mut [u8]) -> bool {
    unsafe { libc::getentropy(bytes.as_mut_ptr().cast(), bytes.len()) == 0 }
}

/// A child process command. Windows needs extra flags here; macOS needs none.
pub fn command(bin: impl AsRef<std::ffi::OsStr>) -> Command {
    Command::new(bin)
}

/// The child and everything it starts, so Stop reaches the whole tree.
pub struct ProcessGroup(i32);

pub fn spawn_group(command: &mut Command) -> std::io::Result<(Child, ProcessGroup)> {
    let child = command.process_group(0).spawn()?;
    let group = ProcessGroup(child.id() as i32);
    Ok((child, group))
}

impl ProcessGroup {
    /// Ask the tree to exit (SIGTERM).
    pub fn terminate(&self) {
        unsafe { libc::kill(-self.0, libc::SIGTERM) };
    }

    /// End the tree now (SIGKILL).
    pub fn kill(&self) {
        unsafe { libc::kill(-self.0, libc::SIGKILL) };
    }
}

pub fn is_executable(path: &Path) -> std::io::Result<bool> {
    Ok(std::fs::metadata(path)?.permissions().mode() & 0o111 != 0)
}

pub fn make_executable(path: &Path) -> std::io::Result<()> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
}

/// Only our user may connect to the socket.
pub fn restrict_to_user(path: &Path) {
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
}

/// Changes when the file is replaced, even by one of the same size and time.
pub fn file_identity(meta: &std::fs::Metadata) -> (u64, u64) {
    (meta.dev(), meta.ino())
}

pub fn claude_desktop_sessions(home: &Path) -> PathBuf {
    home.join("Library/Application Support/Claude/claude-code-sessions")
}

/// Where tools live, in search order: a GUI app doesn't get the shell's PATH. The Codex the ChatGPT and Codex
/// desktop apps ship and keep updated is often newer than a standalone install, so it joins the version race,
/// after the user's own installs, which win a tie.
pub fn tool_dirs(home: &Path) -> Vec<PathBuf> {
    let bundled = ["ChatGPT", "Codex"].map(|app| PathBuf::from(format!("/Applications/{app}.app/Contents/Resources/codex-cli/bin")));
    ["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from).into_iter()
        .chain([home.join(".local/bin")]).chain(bundled).chain([PathBuf::from("/usr/bin")]).collect()
}

/// The files in `dir` that would run as `name`.
pub fn tool_candidates(dir: &Path, name: &str) -> Vec<PathBuf> {
    vec![dir.join(name)]
}

/// The user's `codex` CLI, or the one bundled in the Codex desktop app, for computing hook trust.
pub fn codex_installs(home: &Path) -> Vec<PathBuf> {
    vec![
        home.join(".local/bin/codex"),
        PathBuf::from("/opt/homebrew/bin/codex"),
        PathBuf::from("/usr/local/bin/codex"),
        PathBuf::from("/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex"),
        PathBuf::from("/Applications/Codex.app/Contents/Resources/codex-cli/bin/codex"),
    ]
}

/// A PATH for child processes (gh runs git and credential helpers): the tool's own dir, then the usual ones.
pub fn search_path(bin: &Path) -> std::ffi::OsString {
    let usual = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"].map(PathBuf::from);
    std::env::join_paths(bin.parent().map(Path::to_path_buf).into_iter().chain(usual)).unwrap_or_default()
}

/// Process exits through kqueue: no polling.
/// A kqueue for process exits plus a user event to wake the waiting thread. `close` releases it as soon as
/// the core stops, even while other threads still hold the core; calls after that do nothing.
pub struct ExitWatcher(std::sync::Mutex<i32>);

impl ExitWatcher {
    pub fn new() -> std::io::Result<ExitWatcher> {
        let kq = unsafe { libc::kqueue() };
        if kq < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let watcher = ExitWatcher(std::sync::Mutex::new(kq));
        watcher.user(libc::EV_ADD | libc::EV_CLEAR, 0);
        Ok(watcher)
    }

    fn kq(&self) -> i32 {
        *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn user(&self, flags: u16, fflags: u32) {
        let ev = libc::kevent { ident: 0, filter: libc::EVFILT_USER, flags, fflags, data: 0, udata: std::ptr::null_mut() };
        let kq = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if *kq >= 0 {
            unsafe { libc::kevent(*kq, &ev, 1, std::ptr::null_mut(), 0, std::ptr::null()) };
        }
    }

    /// Register for the process's exit. Returns false only if it has already exited.
    pub fn watch(&self, pid: i32) -> bool {
        let ev = libc::kevent {
            ident: pid as usize,
            filter: libc::EVFILT_PROC,
            flags: libc::EV_ADD | libc::EV_ONESHOT,
            fflags: libc::NOTE_EXIT,
            data: 0,
            udata: std::ptr::null_mut(),
        };
        let kq = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if *kq < 0 {
            return true;
        }
        let ok = unsafe { libc::kevent(*kq, &ev, 1, std::ptr::null_mut(), 0, std::ptr::null()) } == 0;
        ok || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
    }

    /// Block until a watched process exits or `wake` is called. Only the thread that calls `close` waits,
    /// so the descriptor can't be closed under it.
    pub fn wait(&self) -> Exit {
        loop {
            let kq = self.kq();
            if kq < 0 {
                return Exit::Woken;
            }
            let mut ev: libc::kevent = unsafe { std::mem::zeroed() };
            let n = unsafe { libc::kevent(kq, std::ptr::null(), 0, &mut ev, 1, std::ptr::null()) };
            match (n, ev.filter) {
                (1, libc::EVFILT_PROC) => return Exit::Process(ev.ident as i32),
                (1, libc::EVFILT_USER) => return Exit::Woken,
                _ => {}
            }
        }
    }

    pub fn wake(&self) {
        self.user(0, libc::NOTE_TRIGGER);
    }

    pub fn close(&self) {
        let mut kq = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if *kq >= 0 {
            unsafe { libc::close(*kq) };
            *kq = -1;
        }
    }
}

impl Drop for ExitWatcher {
    fn drop(&mut self) {
        self.close();
    }
}
