//! Continue an island chat in a terminal: the core queues the handoff and hands out each launch once
//! (`chatHandoffClaim`); this opens the agent's own resume command in a new console window, which Windows
//! 11 shows in the default terminal app (Windows Terminal), then reports back (`chatHandoffFinish`).
use serde_json::{Value, json};
use std::os::windows::process::CommandExt;
use std::process::Command;
use windows_sys::Win32::System::Threading::CREATE_NEW_CONSOLE;

/// The resume command for a claimed launch, as the macOS launcher builds it.
fn command(launch: &Value) -> Option<Command> {
    let s = |k: &str| launch[k].as_str().map(str::to_string);
    let (bin, cwd, session, agent) = (s("bin")?, s("cwd")?, s("sessionId")?, s("agent")?);
    let mut c = Command::new(bin);
    c.args(launch["args"].as_array().into_iter().flatten().filter_map(|a| a.as_str()));
    if agent == "claude" {
        c.args(["--resume", &session]);
    } else {
        c.args(["resume", &session]);
    }
    if let Some(path) = s("path") {
        c.env("PATH", path);
    }
    c.current_dir(cwd).creation_flags(CREATE_NEW_CONSOLE);
    Some(c)
}

/// Open every launch the core hands out, off the UI thread; each is claimed once, whoever asks.
pub fn process() {
    std::thread::spawn(|| {
        let claims = super::call_now(&json!({"op": "chatHandoffClaim"}));
        for launch in claims["ok"].as_array().into_iter().flatten() {
            let error = match command(launch).map(|mut c| c.spawn()) {
                Some(Ok(_)) => None,
                Some(Err(e)) => Some(format!("Could not open a terminal: {e}")),
                None => Some("The handoff was missing its command.".to_string()),
            };
            let mut finish = json!({"op": "chatHandoffFinish", "id": launch["id"], "token": launch["token"]});
            if let Some(e) = error {
                finish["error"] = json!(e);
            }
            super::send_call(&finish);
        }
    });
}
