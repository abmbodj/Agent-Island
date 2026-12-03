//! Stdio app-server protocol for a single Island-owned Codex turn.
use crate::chat::Settings;
use serde_json::{Value, json};
use std::io::{self, Write};

pub const INITIALIZE: u64 = 1;
pub const THREAD: u64 = 2;
pub const TURN: u64 = 3;

pub fn write(stdin: &mut impl Write, message: &Value) -> io::Result<()> {
    stdin.write_all(message.to_string().as_bytes())?;
    stdin.write_all(b"\n")?;
    stdin.flush()
}

pub fn request(id: u64, method: &str, params: Value) -> Value {
    json!({"id": id, "method": method, "params": params})
}

pub fn initialize() -> Value {
    request(INITIALIZE, "initialize", json!({
        "clientInfo": {"name": "agent-island", "title": "Agent Island", "version": env!("CARGO_PKG_VERSION")},
        "capabilities": {"optOutNotificationMethods": [
            "item/agentMessage/delta", "item/reasoning/summaryTextDelta", "item/reasoning/textDelta",
            "item/commandExecution/outputDelta", "item/fileChange/outputDelta", "thread/tokenUsage/updated"
        ]}
    }))
}

pub fn thread(session: Option<&str>, settings: &Settings) -> Value {
    // Leave cwd to the process default. An explicit cwd on thread/start can grant project trust.
    let mut params = json!({
        "sandbox": settings.mode.as_deref().unwrap_or("workspace-write"),
        "approvalPolicy": "never",
        "model": settings.model
    });
    let method = match session {
        Some(id) => {
            params["threadId"] = json!(id);
            params["excludeTurns"] = json!(true);
            "thread/resume"
        }
        None => "thread/start",
    };
    request(THREAD, method, params)
}

fn input(text: &str) -> Value {
    json!([{"type": "text", "text": text, "text_elements": []}])
}

pub fn start(thread_id: &str, text: &str, settings: &Settings) -> Value {
    request(TURN, "turn/start", json!({
        "threadId": thread_id, "input": input(text), "effort": settings.effort
    }))
}

pub fn steer(id: u64, thread_id: &str, turn_id: &str, text: &str) -> Value {
    request(id, "turn/steer", json!({
        "threadId": thread_id, "expectedTurnId": turn_id, "input": input(text)
    }))
}

/// Map live app-server items to the shapes shared with the existing transcript renderer.
pub fn transcript_event(message: &Value, thread_id: &str) -> Option<Value> {
    let params = &message["params"];
    if params["threadId"] != thread_id { return None; }
    match message["method"].as_str()? {
        "item/started" | "item/completed" => {
            let kind = if message["method"] == "item/started" { "item.started" } else { "item.completed" };
            let item = &params["item"];
            let normalized = match item["type"].as_str()? {
                "agentMessage" => json!({"type": "agent_message", "id": item["id"], "text": item["text"]}),
                "commandExecution" => json!({
                    "type": "command_execution", "id": item["id"], "command": item["command"],
                    "aggregated_output": item["aggregatedOutput"], "exit_code": item["exitCode"],
                    "status": item["status"]
                }),
                "fileChange" => json!({
                    "type": "file_change", "id": item["id"], "changes": item["changes"], "status": item["status"]
                }),
                "collabAgentToolCall" => item.clone(),
                _ => return None,
            };
            Some(json!({"type": kind, "item": normalized}))
        }
        "turn/completed" => match params["turn"]["status"].as_str()? {
            "completed" => Some(json!({"type": "turn.completed"})),
            "interrupted" => Some(json!({"type": "turn.interrupted"})),
            _ => Some(json!({"type": "turn.failed", "error": params["turn"]["error"]})),
        },
        "error" if params["willRetry"] != true => Some(json!({"type": "error", "message": params["error"]["message"]})),
        _ => None,
    }
}
