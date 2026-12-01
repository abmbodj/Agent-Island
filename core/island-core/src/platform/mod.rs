#[cfg(all(test, unix))]
mod tests {
    use super::process;
    use std::process::Command;

    #[test]
    fn a_managed_process_can_be_stopped() {
        let mut command = Command::new("sleep");
        command.arg("30");
        let (mut child, group) = process::spawn(&mut command).unwrap();
        group.terminate(false).unwrap();
        assert!(!child.wait().unwrap().success());
    }

    #[test]
    fn stopping_an_already_exited_group_succeeds() {
        let (mut child, group) = process::spawn(&mut Command::new("true")).unwrap();
        assert!(child.wait().unwrap().success());
        assert!(group.terminate(false).is_ok());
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
    use std::ffi::c_void;
    use std::io::{BufRead, BufReader};
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    #[test]
    fn a_managed_process_can_be_stopped() {
        let mut command = Command::new("cmd.exe");
        command.args(["/C", "ping -n 60 127.0.0.1 >NUL"]).stdout(Stdio::null());
        let (mut child, group) = process::spawn(&mut command).unwrap();
        group.terminate(false).unwrap();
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

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
    }

    #[test]
    fn retained_job_stops_descendant_after_parent_exits() {
        let mut command = Command::new("powershell.exe");
        command.args(["-NoProfile", "-NonInteractive", "-Command",
            "$p = Start-Process ping.exe -ArgumentList '-n','30','127.0.0.1' -PassThru -WindowStyle Hidden; $p.Id"])
            .stdout(Stdio::piped());
        let (mut child, group) = process::spawn(&mut command).unwrap();
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
        let pid: u32 = line.trim().parse().unwrap();
        let handle = unsafe { OpenProcess(0x0010_0000, 0, pid) }; // SYNCHRONIZE
        assert!(!handle.is_null());
        let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
        assert!(child.wait().unwrap().success());
        group.terminate(true).unwrap();
        assert_eq!(unsafe { WaitForSingleObject(handle.as_raw_handle(), 10_000) }, 0);
    }

    #[test]
    fn short_lived_commands_start_successfully() {
        for _ in 0..20 {
            let mut command = Command::new("cmd.exe");
            command.args(["/C", "exit 0"]);
            let (mut child, _group) = process::spawn(&mut command).unwrap();
            assert!(child.wait().unwrap().success());
        }
    }
}
