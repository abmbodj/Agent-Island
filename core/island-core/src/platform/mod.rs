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
pub(crate) mod process;
