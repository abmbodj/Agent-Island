#[cfg(test)]
mod tests {
    use super::Watcher;
    use std::process::{Command, Stdio};
    use std::sync::{mpsc, Arc};
    use std::time::Duration;

    #[test]
    fn process_exit_wakes_watcher() {
        #[cfg(unix)]
        let mut command = { let mut c = Command::new("sleep"); c.arg("30"); c };
        #[cfg(windows)]
        let mut command = { let mut c = Command::new("powershell.exe"); c.args(["-NoProfile", "-NonInteractive", "-Command", "Start-Sleep -Seconds 30"]); c };
        let mut child = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        let watcher = Arc::new(Watcher::new().unwrap());
        assert!(watcher.watch(child.id() as i32));
        let expected = child.id() as i32;
        let (tx, rx) = mpsc::channel();
        let thread_watcher = watcher.clone();
        let thread = std::thread::spawn(move || { let _ = tx.send(thread_watcher.wait()); });
        child.kill().unwrap();
        let _ = child.wait();
        let result = rx.recv_timeout(Duration::from_secs(10));
        if result.is_err() { watcher.shutdown(); }
        thread.join().unwrap();
        assert_eq!(result.unwrap().unwrap(), Some(expected));
    }

    #[test]
    fn shutdown_wakes_an_idle_watcher() {
        let watcher = Arc::new(Watcher::new().unwrap());
        let (tx, rx) = mpsc::channel();
        let thread_watcher = watcher.clone();
        let thread = std::thread::spawn(move || { let _ = tx.send(thread_watcher.wait()); });
        watcher.shutdown();
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap().unwrap(), None);
        thread.join().unwrap();
    }
}
#[cfg(target_os = "macos")]
#[path = "watcher_macos.rs"]
mod native;
#[cfg(windows)]
#[path = "watcher_windows.rs"]
mod native;

pub(crate) use native::Watcher;
