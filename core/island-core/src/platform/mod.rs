#[cfg(all(test, unix))]
mod tests {
    use super::process;
    use std::process::Command;

    #[test]
    fn a_managed_process_can_be_stopped() {
        let mut command = Command::new("sleep");
        command.arg("30");
        process::isolate(&mut command);
        let mut child = command.spawn().unwrap();
        process::terminate(child.id() as i32, false);
        assert!(!child.wait().unwrap().success());
    }
}
#[cfg(windows)]
#[path = "process_windows.rs"]
pub(crate) mod process;
#[cfg(unix)]
pub(crate) mod process;

#[cfg(all(test, windows))]
mod windows_tests {
    use super::process;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    #[test]
    fn a_managed_process_can_be_stopped() {
        let mut command = Command::new("cmd.exe");
        command.args(["/C", "ping -n 60 127.0.0.1 >NUL"]).stdout(Stdio::null());
        process::isolate(&mut command);
        let mut child = command.spawn().unwrap();
        process::terminate(child.id() as i32, false);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                assert!(!status.success());
                break;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("managed process did not stop");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
