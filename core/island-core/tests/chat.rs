//! Composer chats against fake `claude` / `codex` scripts: transcript folding, follow-ups, Stop, failures.
// Fake agents here are POSIX shell scripts. The parsing they share with Windows is the same code.
#![cfg(unix)]
use island_core::chat::Chats;
use island_core::chat::{Image, Settings};
use island_core::pr::Tools;
use serde_json::Value;
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn fixture(name: &str, scripts: &[(&str, &str)]) -> (Tools, PathBuf) {
    let root = std::env::temp_dir().join(format!("island-chat-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("bin")).unwrap();
    for (n, body) in scripts {
        let p = root.join("bin").join(n);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    (Tools { dirs: vec![root.join("bin")] }, root)
}

fn codex_fixture(name: &str, thread: &str, script: &str) -> (Tools, PathBuf) {
    let setup = r#"set -e
IFS= read -r init
echo '{"id":1,"result":{}}'
IFS= read -r initialized
IFS= read -r thread
echo '{"id":2,"result":{"thread":{"id":"THREAD_ID"}}}'
IFS= read -r start
echo '{"id":3,"result":{"turn":{"id":"turn-1"}}}'
emit() {
    printf '{"method":"%s","params":{"threadId":"THREAD_ID","turnId":"turn-1",%s}}\n' "$1" "$2"
}
finish() {
    emit 'turn/completed' '"turn":{"id":"turn-1","status":"completed"}'
}
fail() {
    emit 'turn/completed' '"turn":{"id":"turn-1","status":"failed","error":{"message":"fixture failure"}}'
}"#;
    let script = format!("{}\n{script}", setup.replace("THREAD_ID", thread));
    fixture(name, &[("codex", &script)])
}

fn wait_for(chats: &Chats, id: u64, status: &str) -> Value {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let t = chats.transcript(id, 0).unwrap();
        if t["status"] == status {
            return t;
        }
        assert!(Instant::now() < end, "never reached {status}: {t}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn wait_for_steering(chats: &Chats, id: u64, ready: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let t = chats.transcript(id, 0).unwrap();
        if t["canSteer"] == true && ready(&t) { return t; }
        assert!(t["status"] == "running" && Instant::now() < deadline, "agent did not become ready for steering: {t}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn kinds(t: &Value) -> Vec<String> {
    t["entries"].as_array().unwrap().iter().map(|e| e["kind"].as_str().unwrap().to_string()).collect()
}

#[test]
fn native_plan_outside_selected_plan_mode_becomes_reviewable() {
    let script = r##"read first
echo '{"type":"system","subtype":"init","session_id":"native-plan"}'
echo '{"type":"control_request","request_id":"exit","request":{"subtype":"can_use_tool","tool_name":"ExitPlanMode","input":{"plan":"# Native proposal"}}}'
read response
echo "$response" > "$0.response"
echo '{"type":"result","subtype":"success","is_error":false,"session_id":"native-plan"}'"##;
    let (tools, root) = fixture("native-plan", &[("claude", script)]);
    let chats = Chats::default();
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "make a proposal", vec![], s(None, None, Some("acceptEdits"), false)).unwrap();
    let t = wait_for(&chats, id, "idle");
    assert_eq!(t["plans"][0]["markdown"], "# Native proposal");
    assert_eq!(t["plans"][0]["status"], "ready");
    assert!(std::fs::read_to_string(root.join("bin/claude.response")).unwrap().contains("saved for review"));
}

#[test]
fn implementing_in_default_waits_for_a_versioned_native_permission() {
    let script = r##"read first
if [ -f "$0.planned" ]; then
  echo '{"type":"control_request","request_id":"write-1","request":{"subtype":"can_use_tool","tool_name":"Write","input":{"file_path":"result.txt","content":"revised"}}}'
  read approval
  echo "$approval" > "$0.approval"
else
  touch "$0.planned"
  echo '{"type":"control_request","request_id":"exit","request":{"subtype":"can_use_tool","tool_name":"ExitPlanMode","input":{"plan":"# Write result.txt"}}}'
  read response
fi
echo '{"type":"result","subtype":"success","is_error":false,"session_id":"permission-plan"}'"##;
    let (tools, root) = fixture("plan-permission", &[("claude", script)]);
    let chats = Chats::default();
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "plan", vec![], s(None, None, Some("plan"), false)).unwrap();
    wait_for(&chats, id, "idle");
    chats.plan_action(&tools, id, 1, "implement", None).unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    let t = loop {
        let t = chats.transcript(id, 0).unwrap();
        if !t["approval"].is_null() { break t; }
        assert!(Instant::now() < end, "permission not offered: {t}");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(t["approval"]["tool"], "Write");
    assert!(chats.permission(id, "stale-request", true).is_err());
    chats.permission(id, "write-1", true).unwrap();
    assert!(chats.permission(id, "write-1", true).is_err());
    let t = wait_for(&chats, id, "idle");
    assert!(t["approval"].is_null());
    let response: Value = serde_json::from_str(&std::fs::read_to_string(root.join("bin/claude.approval")).unwrap()).unwrap();
    assert_eq!(response["response"]["response"]["behavior"], "allow");
    assert_eq!(response["response"]["response"]["updatedInput"]["content"], "revised");
}

#[test]
fn stop_immediately_invalidates_an_implementation_permission() {
    let script = r##"read first
if [ -f "$0.planned" ]; then
  trap 'sleep 1; exit 0' TERM
  echo '{"type":"control_request","request_id":"write-1","request":{"subtype":"can_use_tool","tool_name":"Write","input":{"file_path":"result.txt","content":"revised"}}}'
  read approval
else
  touch "$0.planned"
  echo '{"type":"control_request","request_id":"exit","request":{"subtype":"can_use_tool","tool_name":"ExitPlanMode","input":{"plan":"# Write result.txt"}}}'
  read response
fi
echo '{"type":"result","subtype":"success","is_error":false,"session_id":"permission-stop"}'"##;
    let (tools, root) = fixture("plan-permission-stop", &[("claude", script)]);
    let chats = Chats::default();
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "plan", vec![], s(None, None, Some("plan"), false)).unwrap();
    wait_for(&chats, id, "idle");
    chats.plan_action(&tools, id, 1, "implement", None).unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    while chats.transcript(id, 0).unwrap()["approval"].is_null() {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(20));
    }
    chats.stop(id);
    assert!(chats.transcript(id, 0).unwrap()["approval"].is_null());
    assert!(chats.permission(id, "write-1", true).is_err());
    wait_for(&chats, id, "idle");
}

const CLAUDE: &str = r#"echo "$@" >> "$0.args"
echo '{"type":"system","subtype":"init","session_id":"sess-1"}'
echo '{"type":"stream_event","event":{"type":"message_start","message":{"id":"m'$$'"}}}'
echo '{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}}'
echo '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hel"}}}'
echo '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"lo"}}}'
echo '{"type":"assistant","message":{"id":"m'$$'","content":[{"type":"text","text":"Hello"},{"type":"tool_use","id":"t'$$'","name":"Bash","input":{"command":"echo hi"}}]}}'
echo '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t'$$'","content":"hi","is_error":false}]}}'
echo '{"type":"result","subtype":"success","is_error":false,"session_id":"sess-1"}'"#;

#[test]
fn claude_turn_streams_text_and_tool_rows_then_follow_up_resumes() {
    let (tools, root) = fixture("claude", &[("claude", CLAUDE)]);
    let chats = Chats::default();
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "say hello", vec![], Settings::default()).unwrap();
    let t = wait_for(&chats, id, "idle");
    assert_eq!(kinds(&t), ["user", "assistant", "tool"]);
    let e = t["entries"].as_array().unwrap();
    assert_eq!(e[1]["text"], "Hello");
    assert_eq!((e[2]["name"].as_str(), e[2]["input"].as_str(), e[2]["output"].as_str(), e[2]["status"].as_str()), (Some("Bash"), Some("echo hi"), Some("hi"), Some("done")));
    assert_eq!(t["sessionId"], "sess-1");

    chats.send(&tools, id, "again", vec![], Settings::default()).unwrap();
    wait_for(&chats, id, "idle");
    let args = std::fs::read_to_string(root.join("bin/claude.args")).unwrap();
    assert!(args.lines().nth(1).unwrap().contains("--resume sess-1"), "{args}");
    assert_eq!(chats.list()[0]["title"], "say hello");
}

#[test]
fn submitted_follow_ups_wait_for_the_current_turn_and_run_in_order() {
    let script = r#"case "$thread" in
    *thread/resume*) printf '%s\n' "$start" >> follow-ups ;;
    *) while [ ! -f release ]; do sleep 0.02; done ;;
esac
finish"#;
    let (tools, root) = codex_fixture("queue-order", "queue-session", script);
    let chats = Chats::default();
    let id = chats.start(&tools, "codex", root.to_str().unwrap(), "initial", vec![], Settings::default()).unwrap();
    for text in ["first follow-up", "second follow-up"] {
        chats.submit(&tools, id, text, vec![], Settings::default()).unwrap();
    }
    let waiting = chats.transcript(id, 0).unwrap();
    assert_eq!(kinds(&waiting), ["user"]);
    assert_eq!(waiting["queuedMessages"][0]["preview"], "first follow-up");
    assert_eq!(waiting["queuedMessages"][1]["preview"], "second follow-up");
    std::fs::write(root.join("release"), "").unwrap();
    // Observe the agent process starting each follow-up before asking for another transcript.
    let deadline = Instant::now() + Duration::from_secs(5);
    let args = loop {
        let args = std::fs::read_to_string(root.join("follow-ups")).unwrap_or_default();
        if args.lines().count() >= 2 { break args; }
        assert!(Instant::now() < deadline, "queued turns never launched: {args}");
        std::thread::sleep(Duration::from_millis(20));
    };
    let prompts: Vec<_> = args.lines().map(|line| serde_json::from_str::<Value>(line).unwrap()).collect();
    assert_eq!(prompts[0]["params"]["input"][0]["text"], "first follow-up");
    assert_eq!(prompts[1]["params"]["input"][0]["text"], "second follow-up");
    let t = wait_for(&chats, id, "idle");
    let texts: Vec<_> = t["entries"].as_array().unwrap().iter().filter(|e| e["kind"] == "user").map(|e| e["text"].as_str().unwrap()).collect();
    assert_eq!(texts, ["initial", "first follow-up", "second follow-up"]);
    assert!(t["queuedMessages"].as_array().unwrap().is_empty());
}

#[test]
fn a_failed_turn_keeps_queued_messages_available_to_remove() {
    let script = r#"while [ ! -f release ]; do sleep 0.02; done
fail"#;
    let (tools, root) = codex_fixture("queue-paused", "queue-session", script);
    let chats = Chats::default();
    let id = chats.start(&tools, "codex", root.to_str().unwrap(), "initial", vec![], Settings::default()).unwrap();
    chats.submit(&tools, id, "keep until reviewed", vec![], Settings::default()).unwrap();
    std::fs::write(root.join("release"), "").unwrap();
    let paused = wait_for(&chats, id, "idle");
    let message = &paused["queuedMessages"][0];
    assert_eq!(message["preview"], "keep until reviewed");
    let message_id = message["id"].as_u64().unwrap();
    assert!(chats.remove_queued(id, message_id + 1).is_err());
    chats.remove_queued(id, message_id).unwrap();
    assert_eq!(chats.transcript(id, 0).unwrap()["queuedMessages"].as_array().unwrap().len(), 0);
}

#[test]
fn a_paused_message_can_be_sent_without_retyping_it() {
    let script = r#"case "$thread" in
    *thread/resume*) finish;;
    *) while [ ! -f release ]; do sleep 0.02; done
       fail;;
esac"#;
    let (tools, root) = codex_fixture("queue-resume", "queue-session", script);
    let chats = Chats::default();
    let id = chats.start(&tools, "codex", root.to_str().unwrap(), "initial", vec![], Settings::default()).unwrap();
    chats.submit(&tools, id, "send this", vec![], Settings::default()).unwrap();
    std::fs::write(root.join("release"), "").unwrap();
    let paused = wait_for(&chats, id, "idle");
    let message_id = paused["queuedMessages"][0]["id"].as_u64().unwrap();
    chats.send_queued(&tools, id, message_id).unwrap();
    let sent = wait_for(&chats, id, "idle");
    assert!(sent["queuedMessages"].as_array().unwrap().is_empty());
    assert!(sent["entries"].as_array().unwrap().iter().any(|e| e["kind"] == "user" && e["text"] == "send this"));
}

#[test]
fn a_successful_recovery_reply_does_not_release_a_paused_queue() {
    let script = r#"case "$thread" in
    *thread/resume*) finish;;
    *) while [ ! -f release ]; do sleep 0.02; done
       fail;;
esac"#;
    let (tools, root) = codex_fixture("queue-recovery", "queue-session", script);
    let chats = Chats::default();
    let id = chats.start(&tools, "codex", root.to_str().unwrap(), "initial", vec![], Settings::default()).unwrap();
    chats.submit(&tools, id, "hold for review", vec![], Settings::default()).unwrap();
    std::fs::write(root.join("release"), "").unwrap();
    wait_for(&chats, id, "idle");
    chats.submit(&tools, id, "try something else", vec![], Settings::default()).unwrap();
    let recovered = wait_for(&chats, id, "idle");
    assert_eq!(recovered["queuedMessages"][0]["preview"], "hold for review");
    assert_eq!(kinds(&recovered), ["user", "error", "user"]);
    assert_eq!(recovered["entries"][2]["text"], "try something else");
}

#[test]
fn a_queued_message_survives_when_its_agent_cannot_launch() {
    let script = r#"while [ ! -f release ]; do sleep 0.02; done
finish"#;
    let (tools, root) = codex_fixture("queue-launch", "queue-session", script);
    let chats = Chats::default();
    let id = chats.start(&tools, "codex", root.to_str().unwrap(), "initial", vec![], Settings::default()).unwrap();
    wait_for_steering(&chats, id, |_| true);
    chats.submit(&tools, id, "save this", vec![], Settings::default()).unwrap();
    std::fs::remove_file(root.join("bin/codex")).unwrap();
    std::fs::write(root.join("release"), "").unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let paused = loop {
        let t = chats.transcript(id, 0).unwrap();
        if t["status"] != "running" { break t; }
        assert!(Instant::now() < deadline, "queued launch did not settle: {t}");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(paused["queuedMessages"][0]["preview"], "save this");
    assert_eq!(kinds(&paused), ["user"]);
}

#[test]
fn send_now_steers_the_active_codex_turn() {
    let script = r#"set -e
IFS= read -r init
echo '{"id":1,"result":{}}'
IFS= read -r initialized
IFS= read -r thread
echo '{"id":2,"result":{"thread":{"id":"same-thread"}}}'
IFS= read -r start
echo '{"id":3,"result":{"turn":{"id":"same-turn"}}}'
echo '{"method":"item/completed","params":{"threadId":"same-thread","turnId":"same-turn","item":{"type":"agentMessage","id":"before","text":"Working"}}}'
IFS= read -r steer
printf '%s\n' "$steer" > steer.json
while [ ! -f accept ]; do sleep 0.02; done
echo '{"id":4,"result":{"turnId":"same-turn"}}'
echo '{"method":"item/completed","params":{"threadId":"same-thread","turnId":"same-turn","item":{"type":"agentMessage","id":"after","text":"Steered"}}}'
echo '{"method":"turn/completed","params":{"threadId":"same-thread","turn":{"id":"same-turn","status":"completed"}}}'"#;
    let (tools, root) = fixture("steer-codex", &[("codex", script)]);
    let chats = Chats::default();
    let id = chats.start(&tools, "codex", root.to_str().unwrap(), "initial", vec![], Settings::default()).unwrap();
    wait_for_steering(&chats, id, |t| t["entries"][1]["text"] == "Working");
    chats.submit(&tools, id, "change direction", vec![], Settings::default()).unwrap();
    let queued = chats.transcript(id, 0).unwrap();
    let message_id = queued["queuedMessages"][0]["id"].as_u64().unwrap();
    chats.send_queued(&tools, id, message_id).unwrap();
    let pending = chats.transcript(id, 0).unwrap();
    assert_eq!(pending["queuedMessages"][0]["id"], message_id);
    assert_eq!(pending["queuedMessages"][0]["sending"], true);
    assert_eq!(pending["entries"].as_array().unwrap().len(), 2);
    assert!(chats.remove_queued(id, message_id).is_err());
    std::fs::write(root.join("accept"), "").unwrap();
    let sent = wait_for(&chats, id, "idle");
    assert_eq!(kinds(&sent), ["user", "assistant", "user", "assistant"]);
    assert_eq!(sent["entries"][2]["text"], "change direction");
    assert!(sent["queuedMessages"].as_array().unwrap().is_empty());
    let request: Value = serde_json::from_slice(&std::fs::read(root.join("steer.json")).unwrap()).unwrap();
    assert_eq!(request["method"], "turn/steer");
    assert_eq!(request["params"]["expectedTurnId"], "same-turn");
    assert_eq!(request["params"]["threadId"], "same-thread");
    assert_eq!(request["params"]["input"][0]["text"], "change direction");
}

#[test]
fn a_rejected_codex_steer_keeps_the_message_for_manual_retry() {
    let script = r#"IFS= read -r steer
finish
echo '{"id":4,"error":{"code":-32600,"message":"No active turn"}}'"#;
    let (tools, root) = codex_fixture("steer-rejected", "same-thread", script);
    let chats = Chats::default();
    let id = chats.start(&tools, "codex", root.to_str().unwrap(), "initial", vec![], Settings::default()).unwrap();
    chats.submit(&tools, id, "keep this", vec![], Settings::default()).unwrap();
    let ready = wait_for_steering(&chats, id, |_| true);
    let message_id = ready["queuedMessages"][0]["id"].as_u64().unwrap();
    chats.send_queued(&tools, id, message_id).unwrap();
    let paused = wait_for(&chats, id, "idle");
    assert_eq!(kinds(&paused), ["user"]);
    assert_eq!(paused["queuedMessages"][0]["id"], message_id);
    assert_eq!(paused["queuedMessages"][0]["sending"], false);
    assert_eq!(paused["steerError"], "Could not steer this turn: No active turn");
}

#[test]
fn send_now_forwards_a_claude_message_to_the_running_process() {
    let script = r#"set -e
IFS= read -r first
echo '{"type":"system","subtype":"init","session_id":"same-chat"}'
IFS= read -r follow_up
printf '%s\n' "$follow_up" > follow-up.json
uuid=$(printf '%s\n' "$follow_up" | sed 's/.*"uuid":"\([^"]*\)".*/\1/')
# A Claude result may arrive immediately before it takes the new input.
echo '{"type":"result","subtype":"success","is_error":false,"session_id":"same-chat"}'
printf '{"type":"user","isReplay":true,"uuid":"%s"}\n' "$uuid"
echo '{"type":"assistant","message":{"id":"m","content":[{"type":"text","text":"Steered"}]}}'
echo '{"type":"result","subtype":"success","is_error":false,"session_id":"same-chat"}'"#;
    let (tools, root) = fixture("steer-claude", &[("claude", script)]);
    let chats = Chats::default();
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "initial", vec![], Settings::default()).unwrap();
    chats.submit(&tools, id, "change direction", vec![], Settings::default()).unwrap();
    let ready = wait_for_steering(&chats, id, |t| t["sessionId"] == "same-chat");
    let message_id = ready["queuedMessages"][0]["id"].as_u64().unwrap();
    chats.send_queued(&tools, id, message_id).unwrap();
    let sent = wait_for(&chats, id, "idle");
    let forwarded: Value = serde_json::from_slice(&std::fs::read(root.join("follow-up.json")).unwrap()).unwrap();
    assert_eq!(forwarded["message"]["content"][0]["text"], "change direction");
    assert_eq!(sent["entries"][1]["text"], "change direction");
    assert_eq!(sent["entries"][2]["text"], "Steered");
    assert!(sent["queuedMessages"].as_array().unwrap().is_empty());
}

#[test]
fn edit_rows_count_their_added_and_removed_lines() {
    let script = r#"echo '{"type":"system","subtype":"init","session_id":"s"}'
echo '{"type":"stream_event","event":{"type":"message_start","message":{"id":"m"}}}'
echo '{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"e","name":"Edit","input":{}}}}'
printf '%s\n' '{"type":"assistant","message":{"id":"m","content":[{"type":"tool_use","id":"e","name":"Edit","input":{"file_path":"/x/a.rs","old_string":"a\nb","new_string":"a\nc\nd"}},{"type":"tool_use","id":"b","name":"Bash","input":{"command":"ls"}}]}}'
echo '{"type":"result","subtype":"success","is_error":false,"session_id":"s"}'"#;
    let (tools, root) = fixture("diffcount", &[("claude", script)]);
    let chats = Chats::default();
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "edit", vec![], Settings::default()).unwrap();
    let t = wait_for(&chats, id, "idle");
    let e = t["entries"].as_array().unwrap();
    assert_eq!((e[1]["input"].as_str(), e[1]["added"].as_u64(), e[1]["removed"].as_u64()), (Some("/x/a.rs"), Some(2), Some(1)));
    assert_eq!((e[2]["added"].as_u64(), e[2]["removed"].as_u64()), (Some(0), Some(0)));
}

#[test]
fn write_and_replace_all_rows_count_against_the_file_on_disk() {
    let (tools, root) = fixture("diffdisk", &[]);
    let f = root.join("f.txt");
    std::fs::write(&f, "x\nx\nkeep\n").unwrap();
    let f = f.to_str().unwrap();
    let script = format!(r#"echo '{{"type":"system","subtype":"init","session_id":"s"}}'
echo '{{"type":"assistant","message":{{"id":"m","content":[{{"type":"tool_use","id":"w","name":"Write","input":{{"file_path":"{f}","content":"keep"}}}},{{"type":"tool_use","id":"r","name":"Edit","input":{{"file_path":"{f}","old_string":"x","new_string":"y","replace_all":true}}}}]}}}}'
echo '{{"type":"result","subtype":"success","is_error":false,"session_id":"s"}}'"#);
    let bin = root.join("bin/claude");
    std::fs::write(&bin, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let chats = Chats::default();
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "w", vec![], Settings::default()).unwrap();
    let t = wait_for(&chats, id, "idle");
    let e = t["entries"].as_array().unwrap();
    assert_eq!((e[1]["added"].as_u64(), e[1]["removed"].as_u64()), (Some(0), Some(2)));
    assert_eq!((e[2]["added"].as_u64(), e[2]["removed"].as_u64()), (Some(2), Some(2)));
}

#[test]
fn transcript_pull_returns_only_entries_changed_since_the_revision() {
    let (tools, root) = fixture("rev", &[("claude", CLAUDE)]);
    let chats = Chats::default();
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "one", vec![], Settings::default()).unwrap();
    let rev = wait_for(&chats, id, "idle")["rev"].as_u64().unwrap();
    assert!(chats.transcript(id, rev).unwrap()["entries"].as_array().unwrap().is_empty());
    chats.send(&tools, id, "two", vec![], Settings::default()).unwrap();
    wait_for(&chats, id, "idle");
    let t = chats.transcript(id, rev).unwrap();
    let idx: Vec<u64> = t["entries"].as_array().unwrap().iter().map(|e| e["index"].as_u64().unwrap()).collect();
    assert_eq!(idx, [3, 4, 5]);
}

#[test]
fn stop_kills_the_turn_and_leaves_the_chat_usable() {
    let (tools, root) = fixture("stop", &[("claude", "echo '{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"s\"}'\nsleep 30")]);
    let chats = Chats::default();
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "go", vec![], Settings::default()).unwrap();
    assert!(chats.send(&tools, id, "too soon", vec![], Settings::default()).is_err());
    chats.stop(id);
    let t = wait_for(&chats, id, "idle");
    assert_eq!(kinds(&t), ["user", "notice"]);
}

#[test]
fn crash_with_stderr_marks_the_chat_failed_and_keeps_the_reason() {
    let (tools, root) = fixture("crash", &[("claude", "echo 'not logged in' >&2; exit 3")]);
    let chats = Chats::default();
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "go", vec![], Settings::default()).unwrap();
    let t = wait_for(&chats, id, "failed");
    assert_eq!(t["error"], "not logged in");
    assert_eq!(kinds(&t), ["user", "error"]);
}

#[test]
fn missing_binary_and_bad_folder_are_reported() {
    let (tools, root) = fixture("missing", &[]);
    let chats = Chats::default();
    let id = chats.start(&tools, "codex", root.to_str().unwrap(), "go", vec![], Settings::default()).unwrap();
    assert!(wait_for(&chats, id, "failed")["error"].as_str().unwrap().contains("codex"));
    assert!(chats.start(&tools, "claude", "/nonexistent-dir", "go", vec![], Settings::default()).is_err());
    assert!(chats.start(&tools, "claude", root.to_str().unwrap(), "  ", vec![], Settings::default()).is_err());
}

#[test]
fn codex_items_become_messages_and_tool_rows() {
    let script = r#"emit 'item/completed' '"item":{"id":"i0","type":"agentMessage","text":"On it"}'
emit 'item/started' '"item":{"id":"i1","type":"commandExecution","command":"ls"}'
emit 'item/completed' '"item":{"id":"i1","type":"commandExecution","command":"ls","aggregatedOutput":"a","exitCode":2}'
finish"#;
    let (tools, root) = codex_fixture("codex", "th-1", script);
    let chats = Chats::default();
    let id = chats.start(&tools, "codex", root.to_str().unwrap(), "list", vec![], Settings::default()).unwrap();
    let t = wait_for(&chats, id, "idle");
    assert_eq!(kinds(&t), ["user", "assistant", "tool"]);
    assert_eq!(t["entries"][2]["status"], "error");
    assert_eq!(t["sessionId"], "th-1");
}

#[test]
fn text_after_a_thinking_block_is_not_duplicated() {
    let script = r#"echo '{"type":"stream_event","event":{"type":"message_start","message":{"id":"mm"}}}'
echo '{"type":"stream_event","event":{"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}}'
echo '{"type":"stream_event","event":{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Hi"}}}'
echo '{"type":"assistant","message":{"id":"mm","content":[{"type":"text","text":"Hi"}]}}'
echo '{"type":"result","subtype":"success","is_error":false}'"#;
    let (tools, root) = fixture("think", &[("claude", script)]);
    let chats = Chats::default();
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "go", vec![], Settings::default()).unwrap();
    assert_eq!(kinds(&wait_for(&chats, id, "idle")), ["user", "assistant"]);
}

#[test]
fn delete_kills_a_running_turn_and_forgets_the_chat() {
    let (tools, root) = fixture("delete", &[("claude", "echo $$ > \"$0.pid\"\nsleep 30")]);
    let chats = Chats::default();
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "go", vec![], Settings::default()).unwrap();
    let pidfile = root.join("bin/claude.pid");
    let end = Instant::now() + Duration::from_secs(10);
    while !pidfile.exists() {
        assert!(Instant::now() < end, "agent never started");
        std::thread::sleep(Duration::from_millis(20));
    }
    let pid = std::fs::read_to_string(&pidfile).unwrap().trim().to_string();
    chats.delete(id);
    assert!(chats.list().as_array().unwrap().is_empty());
    assert!(chats.transcript(id, 0).is_err());
    let alive = || std::process::Command::new("kill").args(["-0", &pid]).output().unwrap().status.success();
    while alive() {
        assert!(Instant::now() < end, "agent still running after delete");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn handoff_waits_for_exit_and_is_claimed_once() {
    let script = "echo '{\"type\":\"result\",\"session_id\":\"native-session\",\"is_error\":false}'\nexec 1>&-\nwhile [ ! -f \"$0.release\" ]; do sleep 0.02; done";
    let (tools, root) = fixture("handoff-queue", &[("claude", script)]);
    let chats = Chats::default();
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "remember this", vec![], Settings::default()).unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    while chats.transcript(id, 0).unwrap()["sessionId"].is_null() {
        assert!(Instant::now() < end, "native session never arrived");
        std::thread::sleep(Duration::from_millis(10));
    }
    chats.request_handoff(id, "terminal").unwrap();
    chats.cancel_handoff(id).unwrap();
    assert!(chats.transcript(id, 0).unwrap()["handoff"].is_null());
    chats.request_handoff(id, "terminal").unwrap();
    assert_eq!(chats.transcript(id, 0).unwrap()["handoff"]["status"], "queued");
    assert!(chats.send(&tools, id, "blocked", vec![], Settings::default()).is_err());
    assert_eq!(chats.claim_handoffs(&tools), serde_json::json!([]));
    std::fs::write(root.join("bin/claude.release"), "").unwrap();
    let before = wait_for(&chats, id, "idle");
    let claims = chats.claim_handoffs(&tools);
    assert_eq!(claims[0]["sessionId"], "native-session");
    assert_eq!(claims[0]["cwd"], root.to_str().unwrap());
    assert_eq!(claims[0]["bin"], std::fs::canonicalize(root.join("bin/claude")).unwrap().to_str().unwrap());
    assert!(claims[0]["path"].as_str().unwrap().contains(root.join("bin").to_str().unwrap()));
    assert_eq!(chats.claim_handoffs(&tools), serde_json::json!([]));
    assert!(chats.cancel_handoff(id).is_err());
    chats.finish_handoff(id, token(&chats, id), None).unwrap();
    let after = chats.transcript(id, 0).unwrap();
    assert_eq!(after["entries"], before["entries"]);
    assert_eq!(after["handoff"]["status"], "opened");
    assert!(chats.send(&tools, id, "blocked", vec![], Settings::default()).is_err());
    // Opened in Terminal, it can still be continued in another app; cancelling goes back to Terminal.
    chats.request_handoff(id, "iterm").unwrap();
    assert_eq!(chats.transcript(id, 0).unwrap()["handoff"]["target"], "iterm");
    assert!(chats.request_handoff(id, "ghostty").is_err(), "an attempt in flight blocks another");
    chats.cancel_handoff(id).unwrap();
    let back = chats.transcript(id, 0).unwrap();
    assert_eq!((back["handoff"]["status"].as_str(), back["handoff"]["target"].as_str()), (Some("opened"), Some("terminal")));
    chats.request_handoff(id, "terminal").unwrap();
    assert_eq!(chats.claim_handoffs(&tools).as_array().unwrap().len(), 1);
    chats.finish_handoff(id, token(&chats, id), Some("could not reopen")).unwrap();
    assert_eq!(chats.list()[0]["handoff"]["status"], "opened");
    assert!(chats.send(&tools, id, "still blocked", vec![], Settings::default()).is_err());
}

#[test]
fn handoff_cancellation_and_failure_restore_replies() {
    let (tools, root) = fixture("handoff-recover", &[("claude", CLAUDE)]);
    let chats = Chats::default();
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "hello", vec![], Settings::default()).unwrap();
    wait_for(&chats, id, "idle");
    assert!(chats.request_handoff(id, "codexDesktop").is_err());
    assert!(chats.request_handoff(id, "unknown").is_err());
    assert!(chats.finish_handoff(id, token(&chats, id), None).is_err());
    chats.request_handoff(id, "claudeDesktop").unwrap();
    chats.cancel_handoff(id).unwrap();
    assert!(chats.transcript(id, 0).unwrap()["handoff"].is_null());
    chats.send(&tools, id, "again", vec![], Settings::default()).unwrap();
    wait_for(&chats, id, "idle");
    chats.request_handoff(id, "ghostty").unwrap();
    chats.claim_handoffs(&tools);
    assert!(chats.send(&tools, id, "launching", vec![], Settings::default()).is_err());
    chats.finish_handoff(id, token(&chats, id), Some("Ghostty could not open")).unwrap();
    let t = chats.transcript(id, 0).unwrap();
    assert!(t["handoff"].is_null());
    assert_eq!(t["handoffError"], "Ghostty could not open");
    chats.send(&tools, id, "recovered", vec![], Settings::default()).unwrap();
    wait_for(&chats, id, "idle");
    chats.request_handoff(id, "terminal").unwrap();
    chats.delete(id);
    assert_eq!(chats.claim_handoffs(&tools), serde_json::json!([]));
    assert!(chats.request_handoff(id, "terminal").is_err());
    assert!(chats.finish_handoff(id, token(&chats, id), None).is_err());
}

#[test]
fn handoff_claim_validates_session_executable_and_folder_at_claim_time() {
    let chats = Chats::default();
    let (tools, root) = fixture("handoff-session", &[("claude", r#"read first
echo '{"type":"result","subtype":"success","is_error":false}'"#)]);
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "hello", vec![], Settings::default()).unwrap();
    wait_for(&chats, id, "idle");
    chats.request_handoff(id, "claudeDesktop").unwrap();
    assert_eq!(chats.claim_handoffs(&tools), serde_json::json!([]));
    let t = chats.transcript(id, 0).unwrap();
    assert!(t["handoff"].is_null());
    assert!(t["handoffError"].as_str().unwrap().contains("session"));
    for missing in ["binary", "folder", "permissions"] {
        let (tools, root) = fixture(&format!("handoff-{missing}"), &[("claude", CLAUDE)]);
        let id = chats.start(&tools, "claude", root.to_str().unwrap(), "hello", vec![], Settings::default()).unwrap();
        wait_for(&chats, id, "idle");
        chats.request_handoff(id, "iterm").unwrap();
        match missing {
            "binary" => std::fs::remove_file(root.join("bin/claude")).unwrap(),
            "folder" => std::fs::remove_dir_all(&root).unwrap(),
            _ => std::fs::set_permissions(root.join("bin/claude"), std::fs::Permissions::from_mode(0o644)).unwrap(),
        }
        assert_eq!(chats.claim_handoffs(&tools), serde_json::json!([]));
        let t = chats.transcript(id, 0).unwrap();
        assert!(t["handoff"].is_null());
        assert!(!t["handoffError"].as_str().unwrap().is_empty());
    }
}

#[test]
fn concurrent_claims_launch_a_chat_only_once() {
    let (tools, root) = fixture("handoff-concurrent", &[("claude", CLAUDE)]);
    let chats = Chats::default();
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "hello", vec![], Settings::default()).unwrap();
    wait_for(&chats, id, "idle");
    chats.request_handoff(id, "terminal").unwrap();
    std::thread::scope(|scope| {
        let a = scope.spawn(|| chats.claim_handoffs(&tools).as_array().unwrap().len());
        let b = scope.spawn(|| chats.claim_handoffs(&tools).as_array().unwrap().len());
        assert_eq!(a.join().unwrap() + b.join().unwrap(), 1);
    });
}

#[test]
fn handoff_preserves_the_discovered_symlink_directory_for_env_runtimes() {
    let (tools, root) = fixture("handoff-symlink", &[("island-test-runtime", "exec /bin/sh \"$@\"")]);
    let real = root.join("package/claude");
    std::fs::create_dir_all(real.parent().unwrap()).unwrap();
    std::fs::write(&real, "#!/usr/bin/env island-test-runtime\necho '{\"type\":\"result\",\"session_id\":\"symlink-session\",\"is_error\":false}'\n").unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink(&real, root.join("bin/claude")).unwrap();
    let chats = Chats::default();
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "hello", vec![], Settings::default()).unwrap();
    assert_eq!(wait_for(&chats, id, "idle")["sessionId"], "symlink-session");
    chats.request_handoff(id, "terminal").unwrap();
    let claims = chats.claim_handoffs(&tools);
    let claim = &claims[0];
    let resumed = std::process::Command::new(claim["bin"].as_str().unwrap())
        .args(["--resume", claim["sessionId"].as_str().unwrap()])
        .env("PATH", claim["path"].as_str().unwrap())
        .current_dir(claim["cwd"].as_str().unwrap()).output().unwrap();
    assert!(resumed.status.success(), "{}", String::from_utf8_lossy(&resumed.stderr));
    assert!(String::from_utf8_lossy(&resumed.stdout).contains("symlink-session"));
}

#[test]
fn delayed_launcher_failure_after_opened_preserves_read_only_history() {
    let (tools, root) = fixture("handoff-delayed", &[("claude", CLAUDE)]);
    let chats = Chats::default();
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "hello", vec![], Settings::default()).unwrap();
    wait_for(&chats, id, "idle");
    chats.request_handoff(id, "terminal").unwrap();
    chats.claim_handoffs(&tools);
    chats.finish_handoff(id, token(&chats, id), None).unwrap();
    chats.finish_handoff(id, token(&chats, id), Some("CLI exited with code 1")).unwrap();
    let t = chats.transcript(id, 0).unwrap();
    assert_eq!(t["handoff"]["status"], "opened");
    assert_eq!(t["handoffError"], "CLI exited with code 1");
    assert!(chats.send(&tools, id, "retry here", vec![], Settings::default()).is_err());
    chats.request_handoff(id, "terminal").unwrap();
    assert_eq!(chats.claim_handoffs(&tools).as_array().unwrap().len(), 1);
    chats.finish_handoff(id, token(&chats, id), Some("retry failed")).unwrap();
    assert!(chats.send(&tools, id, "still read only", vec![], Settings::default()).is_err());
}

fn token(chats: &Chats, id: u64) -> u64 {
    chats.transcript(id, 0).ok().and_then(|t| t["handoff"]["token"].as_u64()).unwrap_or(0)
}

#[test]
fn stale_launcher_callbacks_cannot_change_a_later_attempt() {
    let (tools, root) = fixture("handoff-stale", &[("claude", CLAUDE)]);
    let chats = Chats::default();
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "hello", vec![], Settings::default()).unwrap();
    wait_for(&chats, id, "idle");
    chats.request_handoff(id, "terminal").unwrap();
    let cancelled = token(&chats, id);
    chats.cancel_handoff(id).unwrap();
    chats.request_handoff(id, "terminal").unwrap();
    let first = chats.claim_handoffs(&tools)[0]["token"].as_u64().unwrap();
    assert!(first > cancelled);
    chats.finish_handoff(id, first, None).unwrap();
    chats.finish_handoff(id, first, None).unwrap(); // duplicate success is harmless
    chats.request_handoff(id, "terminal").unwrap();
    let reopened = chats.claim_handoffs(&tools)[0]["token"].as_u64().unwrap();
    assert!(reopened > first);
    assert!(chats.finish_handoff(id, first, Some("old failure")).is_err());
    assert_eq!(chats.transcript(id, 0).unwrap()["handoff"]["status"], "launching");
    assert!(chats.transcript(id, 0).unwrap()["handoffError"].is_null());
    chats.finish_handoff(id, reopened, None).unwrap();
    chats.finish_handoff(id, reopened, Some("reopened CLI exited nonzero")).unwrap();
    assert_eq!(chats.transcript(id, 0).unwrap()["handoff"]["status"], "opened");
    assert!(chats.send(&tools, id, "still read only", vec![], Settings::default()).is_err());
}

#[test]
fn codex_resumed_turns_keep_messages_and_tools_when_item_ids_repeat() {
    let script = r#"case "$thread" in *thread/resume*) text=MARKER;; *) text=Saved;; esac
emit 'item/completed' '"item":{"id":"item_0","type":"agentMessage","text":"'"$text"'"}'
emit 'item/started' '"item":{"id":"item_1","type":"commandExecution","command":"echo '"$text"'"}'
emit 'item/completed' '"item":{"id":"item_1","type":"commandExecution","command":"echo '"$text"'","aggregatedOutput":"'"$text"'","exitCode":0}'
finish"#;
    let (tools, root) = codex_fixture("codex-repeat-ids", "native-history", script);
    let chats = Chats::default();
    let id = chats.start(&tools, "codex", root.to_str().unwrap(), "remember marker", vec![], Settings::default()).unwrap();
    let first = wait_for(&chats, id, "idle");
    chats.send(&tools, id, "recall marker", vec![], Settings::default()).unwrap();
    let t = wait_for(&chats, id, "idle");
    assert_eq!(kinds(&t), ["user", "assistant", "tool", "user", "assistant", "tool"]);
    assert_eq!(t["entries"][1]["text"], "Saved");
    assert_eq!(t["entries"][4]["text"], "MARKER");
    assert_eq!(t["entries"][2]["output"], "Saved");
    assert_eq!(t["entries"][5]["output"], "MARKER");
    assert_eq!(t["entries"][2], first["entries"][2]);
    assert_eq!(t["sessionId"], "native-history");
    chats.request_handoff(id, "terminal").unwrap();
    assert_eq!(chats.claim_handoffs(&tools)[0]["sessionId"], "native-history");
    assert_eq!(chats.transcript(id, 0).unwrap()["entries"], t["entries"]);
}

fn s(model: Option<&str>, effort: Option<&str>, mode: Option<&str>, fast: bool) -> Settings {
    Settings { model: model.map(Into::into), effort: effort.map(Into::into), mode: mode.map(Into::into), fast, name: None, ultracode: false }
}

#[test]
fn claude_settings_become_flags_on_start_and_on_resume() {
    let (tools, root) = fixture("claude-flags", &[("claude", CLAUDE)]);
    let chats = Chats::default();
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "plan it", vec![], s(Some("opus"), Some("high"), Some("plan"), true)).unwrap();
    wait_for(&chats, id, "idle");
    chats.send(&tools, id, "go", vec![], s(None, None, Some("acceptEdits"), false)).unwrap();
    wait_for(&chats, id, "idle");
    let args = std::fs::read_to_string(root.join("bin/claude.args")).unwrap();
    let lines: Vec<&str> = args.lines().collect();
    assert!(lines[0].contains("--model opus --effort high --permission-mode plan --settings {\"fastMode\":true}"), "{args}");
    assert!(lines[1].contains("--permission-mode acceptEdits --resume sess-1"), "{args}");
    assert!(!lines[1].contains("--model"), "Default passes no flag: {args}");
}

#[test]
fn codex_defaults_to_workspace_write_and_maps_model_and_reasoning() {
    let script = r#"printf '%s\n' "$thread" "$start" >> requests
finish"#;
    let (tools, root) = codex_fixture("codex-flags", "th-1", script);
    let chats = Chats::default();
    let id = chats.start(&tools, "codex", root.to_str().unwrap(), "hi", vec![], Settings::default()).unwrap();
    wait_for(&chats, id, "idle");
    chats.send(&tools, id, "more", vec![], s(Some("gpt-6-sol"), Some("xhigh"), Some("danger-full-access"), false)).unwrap();
    wait_for(&chats, id, "idle");
    let requests = std::fs::read_to_string(root.join("requests")).unwrap();
    let requests: Vec<Value> = requests.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(requests[0]["method"], "thread/start");
    assert_eq!(requests[0]["params"]["sandbox"], "workspace-write");
    assert_eq!(requests[0]["params"]["approvalPolicy"], "never");
    assert_eq!(requests[2]["method"], "thread/resume");
    assert_eq!(requests[2]["params"]["threadId"], "th-1");
    assert_eq!(requests[2]["params"]["sandbox"], "danger-full-access");
    assert_eq!(requests[2]["params"]["model"], "gpt-6-sol");
    assert_eq!(requests[3]["params"]["effort"], "xhigh");
}

#[test]
fn settings_that_could_smuggle_flags_or_unknown_modes_are_refused() {
    let (tools, root) = fixture("bad-settings", &[("claude", CLAUDE), ("codex", "exit 0")]);
    let dir = root.to_str().unwrap();
    let chats = Chats::default();
    for bad in [
        s(Some("--dangerously-skip-permissions"), None, None, false),
        s(None, Some("high max"), None, false),
        s(None, Some("high\"x"), None, false),
        s(Some(""), None, None, false),
        s(None, None, Some("manual"), false),
        s(None, None, Some("dontAsk"), false),
    ] {
        assert!(chats.start(&tools, "claude", dir, "x", vec![], bad.clone()).is_err(), "{bad:?}");
    }
    // Modes follow the installed CLI, so a well-formed one goes to it; anything flag-like never does.
    for bad in ["--full-auto", "read only", "", "x\"y"] {
        assert!(chats.start(&tools, "codex", dir, "x", vec![], s(None, None, Some(bad), false)).is_err(), "{bad}");
    }
    assert!(chats.start(&tools, "codex", dir, "x", vec![], s(None, None, None, true)).is_err(), "fast is Claude only");
    assert!(chats.list().as_array().unwrap().is_empty(), "a refused start leaves no chat behind");

    let id = chats.start(&tools, "claude", dir, "ok", vec![], Settings::default()).unwrap();
    wait_for(&chats, id, "idle");
    assert!(chats.send(&tools, id, "x", vec![], s(None, None, Some("manual"), false)).is_err());
    assert_eq!(kinds(&chats.transcript(id, 0).unwrap()).iter().filter(|k| *k == "user").count(), 1, "a refused send adds no message");
}

#[test]
fn a_caption_marks_the_first_turn_and_every_change_of_settings() {
    let (tools, root) = fixture("caption", &[("claude", CLAUDE)]);
    let chats = Chats::default();
    let plan = Settings { name: Some("Opus 5.5".into()), ..s(Some("opus"), Some("xhigh"), Some("plan"), true) };
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "one", vec![], plan.clone()).unwrap();
    wait_for(&chats, id, "idle");
    chats.send(&tools, id, "two", vec![], plan).unwrap();
    wait_for(&chats, id, "idle");
    chats.send(&tools, id, "three", vec![], Settings::default()).unwrap();
    let t = wait_for(&chats, id, "idle");
    let captions: Vec<&str> = t["entries"].as_array().unwrap().iter()
        .filter(|e| e["kind"] == "user").map(|e| e["caption"].as_str().unwrap()).collect();
    assert_eq!(captions, ["Plan · Opus 5.5 · Extra high · Fast", "", "Default"], "same settings: no caption; a change back to all-Default says so");
    assert_eq!(t["settings"]["mode"], Value::Null);
    assert_eq!(chats.list()[0]["settings"]["fast"], false);
}

#[test]
fn a_terminal_handoff_carries_the_chats_last_flags() {
    let (tools, root) = fixture("handoff-flags", &[("claude", CLAUDE)]);
    let chats = Chats::default();
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "one", vec![], s(Some("opus"), None, Some("plan"), false)).unwrap();
    wait_for(&chats, id, "idle");
    chats.request_handoff(id, "terminal").unwrap();
    let claim = chats.claim_handoffs(&tools);
    assert_eq!(claim[0]["args"], serde_json::json!(["--model", "opus", "--permission-mode", "plan"]));
}

#[test]
fn ultracode_rides_in_the_same_settings_json_as_fast_mode_and_is_claude_only() {
    let (tools, root) = fixture("ultracode", &[("claude", CLAUDE), ("codex", "exit 0")]);
    let dir = root.to_str().unwrap();
    let chats = Chats::default();
    let ultra = Settings { ultracode: true, name: Some("Opus 5.5".into()), ..s(Some("opus"), None, None, true) };
    let id = chats.start(&tools, "claude", dir, "go", vec![], ultra).unwrap();
    let t = wait_for(&chats, id, "idle");
    let args = std::fs::read_to_string(root.join("bin/claude.args")).unwrap();
    assert!(args.contains("--model opus --settings {\"fastMode\":true,\"ultracode\":true}"), "{args}");
    assert_eq!(t["entries"][0]["caption"], "Opus 5.5 · Fast · Ultracode");
    assert!(chats.start(&tools, "codex", dir, "x", vec![], Settings { ultracode: true, ..Settings::default() }).is_err());
}

#[test]
fn ask_user_question_waits_for_an_answer_and_images_ride_in_the_user_message() {
    let script = r#"read first
echo "$first" >> "$0.in"
echo '{"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","input":{"questions":[{"question":"Which?","options":[{"label":"A"}]}]}}}'
read resp
echo "$resp" >> "$0.in"
echo '{"type":"result","subtype":"success","is_error":false,"session_id":"s"}'"#;
    let (tools, root) = fixture("question", &[("claude", script)]);
    let chats = Chats::default();
    let img = Image { media_type: "image/png".into(), data: "QUJD".into() };
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "look", vec![img.clone()], Settings::default()).unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    while chats.transcript(id, 0).unwrap()["question"].is_null() {
        assert!(Instant::now() < end, "no question arrived");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(chats.transcript(id, 0).unwrap()["entries"][0]["images"], 1);
    assert_eq!(chats.list()[0]["needsInput"], true);
    chats.answer(id, Some(serde_json::json!({"Which?": "A"}))).unwrap();
    let t = wait_for(&chats, id, "idle");
    assert!(t["question"].is_null());
    assert_ne!(chats.list()[0]["needsInput"], true);
    let log = std::fs::read_to_string(root.join("bin/claude.in")).unwrap();
    assert!(log.contains("\"data\":\"QUJD\"") && log.contains("\"text\":\"look\""), "{log}");
    assert!(log.contains("\"behavior\":\"allow\"") && log.contains("\"answers\":{\"Which?\":\"A\"}"), "{log}");
    assert!(chats.start(&tools, "codex", root.to_str().unwrap(), "x", vec![img], Settings::default()).is_err(), "images are Claude only");
}

#[test]
fn other_tool_permissions_are_denied_and_skip_declines_the_question() {
    let script = r#"read first
echo '{"type":"control_request","request_id":"b1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{}}}'
read denied
echo "$denied" >> "$0.in"
echo '{"type":"control_request","request_id":"q1","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","input":{"questions":[]}}}'
read skipped
echo "$skipped" >> "$0.in"
echo '{"type":"result","subtype":"success","is_error":false,"session_id":"s"}'"#;
    let (tools, root) = fixture("deny", &[("claude", script)]);
    let chats = Chats::default();
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "go", vec![], Settings::default()).unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    while chats.transcript(id, 0).unwrap()["question"].is_null() {
        assert!(Instant::now() < end, "no question arrived");
        std::thread::sleep(Duration::from_millis(20));
    }
    chats.answer(id, None).unwrap();
    wait_for(&chats, id, "idle");
    let log = std::fs::read_to_string(root.join("bin/claude.in")).unwrap();
    let lines: Vec<&str> = log.lines().collect();
    assert!(lines[0].contains("\"request_id\":\"b1\"") && lines[0].contains("\"behavior\":\"deny\""), "{log}");
    assert!(lines[1].contains("\"request_id\":\"q1\"") && lines[1].contains("\"behavior\":\"deny\""), "{log}");
}

#[test]
fn plans_stream_revise_and_implement_exact_version_once() {
    let script = r##"echo "$@" >> "$0.args"
read first; echo "$first" >> "$0.in"
printf '%s\n' '{"type":"system","subtype":"init","session_id":"plan-session"}'
printf '%s\n' '{"type":"stream_event","event":{"type":"message_start","message":{"id":"m'$$'"}}}'
printf '%s\n' '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"# Full plan\n\n- preserve content"}}}'
case " $* " in *"--permission-mode default"*) ;;
*)
printf '%s\n' '{"type":"control_request","request_id":"exit","request":{"subtype":"can_use_tool","tool_name":"ExitPlanMode","input":{"plan":"# Full plan\n\n- preserve content"}}}'
read response; echo "$response" >> "$0.in"
;; esac
printf '%s\n' '{"type":"result","subtype":"success","is_error":false,"session_id":"plan-session"}'"##;
    let (tools, root) = fixture("plan-review", &[("claude", script)]);
    let chats = Chats::default();
    let id = chats.start(&tools,"claude",root.to_str().unwrap(),"plan",vec![],s(Some("opus"),Some("high"),Some("plan"),true)).unwrap();
    let t = wait_for(&chats,id,"idle");
    assert_eq!(t["plans"][0]["markdown"], "# Full plan\n\n- preserve content");
    assert_eq!(t["plans"][0]["status"], "ready");
    assert_eq!(kinds(&t).last().unwrap(), "plan", "the plan comes after the turn's text");
    assert!(chats.plan_action(&tools,id,1,"revise",Some("  ")).is_err());
    chats.plan_action(&tools,id,1,"revise",Some("Use tests")).unwrap();
    let t = wait_for(&chats,id,"idle");
    assert_eq!(t["plans"][0]["status"], "superseded");
    assert_eq!(t["plans"][1]["status"], "ready");
    assert!(chats.plan_action(&tools,id,1,"implement",None).is_err());
    chats.plan_action(&tools,id,2,"implement",None).unwrap();
    assert!(chats.plan_action(&tools,id,2,"implement",None).is_err());
    let t = wait_for(&chats,id,"idle");
    assert!(t["settings"]["mode"].is_null());
    let args=std::fs::read_to_string(root.join("bin/claude.args")).unwrap();
    let lines: Vec<_> = args.lines().collect(); assert_eq!(lines.len(),3);
    assert!(lines[1].contains("--permission-mode plan"));
    assert!(lines[2].contains("--permission-mode default"));
    assert!(lines[2].contains("--model opus --effort high"));
    let input=std::fs::read_to_string(root.join("bin/claude.in")).unwrap();
    assert!(input.contains("Use tests")); assert!(input.contains("Implement plan version 2"));
    assert!(input.contains("preserve content"));
    assert!(!input.contains("\"behavior\":\"allow\""));
}

#[test]
fn incomplete_plans_leave_no_card_and_rejection_does_not_launch() {
    let script = r##"printf '%s\n' '{"type":"assistant","message":{"id":"p","content":[{"type":"text","text":"# Partial"}]}}'
exit 0"##;
    let (tools,root)=fixture("plan-incomplete", &[("claude",script)]);
    let chats=Chats::default();
    let id=chats.start(&tools,"claude",root.to_str().unwrap(),"plan",vec![],s(None,None,Some("plan"),false)).unwrap();
    let t=wait_for(&chats,id,"idle");
    assert_eq!(t["plans"].as_array().unwrap().len(),0);
    assert!(!kinds(&t).contains(&"plan".into()));
    assert!(chats.plan_action(&tools,id,1,"implement",None).is_err());

    let (tools,root)=fixture("plan-reject", &[("claude",CLAUDE)]);
    let id=chats.start(&tools,"claude",root.to_str().unwrap(),"plan",vec![],s(None,None,Some("plan"),false)).unwrap();
    wait_for(&chats,id,"idle");
    chats.request_handoff(id,"terminal").unwrap();
    assert!(chats.plan_action(&tools,id,1,"reject",None).is_err());
    chats.cancel_handoff(id).unwrap();
    chats.plan_action(&tools,id,1,"reject",None).unwrap();
    assert_eq!(chats.transcript(id,0).unwrap()["plans"][0]["status"],"rejected");
    assert_eq!(std::fs::read_to_string(root.join("bin/claude.args")).unwrap().lines().count(),1);
}

#[test]
fn plan_launch_failure_can_retry_and_restores_previous_permissions() {
    let (tools,root)=fixture("plan-retry", &[("claude",CLAUDE)]);
    let chats=Chats::default();
    let id=chats.start(&tools,"claude",root.to_str().unwrap(),"first",vec![],s(Some("opus"),None,Some("acceptEdits"),true)).unwrap();
    wait_for(&chats,id,"idle");
    chats.send(&tools,id,"plan",vec![],s(Some("opus"),None,Some("plan"),true)).unwrap();
    wait_for(&chats,id,"idle");
    std::fs::rename(root.join("bin/claude"),root.join("bin/saved")).unwrap();
    assert!(chats.plan_action(&tools,id,1,"implement",None).is_err());
    assert_eq!(chats.transcript(id,0).unwrap()["plans"][0]["status"],"ready");
    std::fs::rename(root.join("bin/saved"),root.join("bin/claude")).unwrap();
    std::thread::scope(|scope| {
        let a=scope.spawn(|| chats.plan_action(&tools,id,1,"implement",None));
        let b=scope.spawn(|| chats.plan_action(&tools,id,1,"implement",None));
        assert_ne!(a.join().unwrap().is_ok(),b.join().unwrap().is_ok());
    });
    let t=wait_for(&chats,id,"idle");
    assert_eq!(t["settings"]["mode"],"acceptEdits");
    let args=std::fs::read_to_string(root.join("bin/claude.args")).unwrap();
    assert_eq!(args.lines().count(),3); assert!(args.lines().last().unwrap().contains("--permission-mode acceptEdits"));
}

#[test]
fn ordinary_turns_supersede_previous_ready_plan_even_when_new_planning_fails() {
    for mode in [None, Some("plan")] {
        let (tools, root) = fixture("plan-replaced", &[("claude", CLAUDE)]);
        let chats = Chats::default();
        let id = chats.start(&tools,"claude",root.to_str().unwrap(),"plan",vec![],s(None,None,Some("plan"),false)).unwrap();
        wait_for(&chats,id,"idle");
        std::fs::remove_file(root.join("bin/claude")).unwrap();
        chats.send(&tools,id,"A different direction",vec![],s(None,None,mode,false)).unwrap();
        let t = chats.transcript(id,0).unwrap();
        assert_eq!(t["plans"][0]["status"],"superseded");
        assert!(chats.plan_action(&tools,id,1,"implement",None).is_err());
    }
}

#[test]
fn explicit_revision_generation_failure_keeps_reviewed_plan_retryable() {
    let (tools, root) = fixture("plan-revise-failed", &[("claude", CLAUDE)]);
    let chats = Chats::default();
    let id = chats.start(&tools,"claude",root.to_str().unwrap(),"plan",vec![],s(None,None,Some("plan"),false)).unwrap();
    let ready = wait_for(&chats,id,"idle");
    let markdown = ready["plans"][0]["markdown"].clone();
    std::fs::write(root.join("bin/claude"), "#!/bin/sh\nexit 1\n").unwrap();
    chats.plan_action(&tools,id,1,"revise",Some("Use a different approach")).unwrap();
    let failed = wait_for(&chats,id,"failed");
    assert_eq!(failed["plans"][0]["status"], "ready");
    assert_eq!(failed["plans"][0]["markdown"], markdown);
    assert_eq!(failed["plans"].as_array().unwrap().len(), 1);
    chats.plan_action(&tools,id,1,"reject",None).unwrap();
}

#[test]
fn signed_out_plan_turn_shows_one_sign_in_error_and_no_plan() {
    // What `claude -p` prints when its OAuth session can't be refreshed.
    let script = r##"printf '%s\n' '{"type":"assistant","message":{"id":"a","model":"<synthetic>","content":[{"type":"text","text":"Failed to authenticate: OAuth session expired and could not be refreshed"}]}}'
printf '%s\n' '{"type":"result","subtype":"success","is_error":true,"result":"Failed to authenticate: OAuth session expired and could not be refreshed"}'
exit 1"##;
    let (tools, root) = fixture("plan-signed-out", &[("claude", script)]);
    let chats = Chats::default();
    let id = chats.start(&tools,"claude",root.to_str().unwrap(),"plan",vec![],s(None,None,Some("plan"),false)).unwrap();
    let t = wait_for(&chats,id,"idle");
    assert_eq!(t["plans"].as_array().unwrap().len(), 0);
    assert_eq!(kinds(&t), ["user", "error"]);
    assert_eq!(t["entries"][1]["status"], "signedOut");
}

#[test]
fn sign_in_replays_the_turn_that_failed_signed_out() {
    let script = r##"echo "$@" >> "$0.args"
if [ "$1" = auth ]; then touch "$0.signed"; exit 0; fi
read first
if [ ! -f "$0.signed" ]; then
printf '%s\n' '{"type":"assistant","message":{"id":"a","content":[{"type":"text","text":"Failed to authenticate: OAuth session expired and could not be refreshed"}]}}'
printf '%s\n' '{"type":"result","subtype":"success","is_error":true,"result":"Failed to authenticate: OAuth session expired and could not be refreshed"}'
exit 1
fi
printf '%s\n' '{"type":"assistant","message":{"id":"b","content":[{"type":"text","text":"# Plan"}]}}'
printf '%s\n' '{"type":"result","subtype":"success","is_error":false,"session_id":"s"}'"##;
    let (tools, root) = fixture("sign-in", &[("claude", script)]);
    let chats = Chats::default();
    let id = chats.start(&tools,"claude",root.to_str().unwrap(),"plan it",vec![],s(None,None,Some("plan"),false)).unwrap();
    let t = wait_for(&chats,id,"idle");
    assert_eq!(t["entries"].as_array().unwrap().last().unwrap()["status"], "signedOut");
    chats.login(&tools,id).unwrap();
    assert!(chats.login(&tools,id).is_err(), "one sign-in at a time");
    let end = Instant::now() + Duration::from_secs(10);
    let t = loop {
        let t = chats.transcript(id,0).unwrap();
        if t["plans"][0]["status"] == "ready" { break t }
        assert!(Instant::now() < end, "never replayed: {t}");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(t["plans"][0]["markdown"], "# Plan");
    let args = std::fs::read_to_string(root.join("bin/claude.args")).unwrap();
    let lines: Vec<_> = args.lines().collect();
    assert_eq!(lines[1], "auth login");
    assert!(lines[2].contains("--permission-mode plan"), "{args}");
    assert!(chats.login(&tools,id).is_err(), "signed in chats have nothing to replay");
}

#[test]
fn opening_history_defers_reading_until_the_first_transcript_request() {
    let (_, root) = fixture("deferred-history", &[]);
    let file = root.join("history.jsonl");
    let message = |text| format!("{}\n", serde_json::json!({
        "type": "user", "uuid": "u1", "message": { "role": "user", "content": text }
    }));
    std::fs::write(&file, message("before")).unwrap();
    let chats = Chats::default();
    let id = chats.open_history("claude", root.to_str().unwrap(), "history", file.to_str().unwrap()).unwrap();
    std::fs::write(&file, message("after")).unwrap();
    assert_eq!(chats.transcript(id, 0).unwrap()["entries"][0]["text"], "after");
    chats.discard_history(id);
    assert!(chats.transcript(id, 0).is_err());
}

#[test]
fn a_long_history_opens_at_its_recent_end() {
    let (_, root) = fixture("long-history", &[]);
    let file = root.join("long.jsonl");
    let line = |i: usize| format!("{}\n", serde_json::json!({
        "type": "user", "uuid": format!("u{i}"), "message": { "role": "user", "content": format!("message {i} {}", "x".repeat(200)) }
    }));
    let mut text = String::new();
    let mut i = 0;
    while (text.len() as u64) < island_core::chat::HISTORY_WINDOW * 2 { text += &line(i); i += 1; }
    std::fs::write(&file, &text).unwrap();
    let chats = Chats::default();
    let id = chats.open_history("claude", root.to_str().unwrap(), "long", file.to_str().unwrap()).unwrap();
    let t = chats.transcript(id, 0).unwrap();
    let entries = t["entries"].as_array().unwrap();
    assert_eq!(entries[0]["kind"], "notice");
    // Every shown message is whole, and the newest is last.
    assert!(entries[1..].iter().all(|e| e["text"].as_str().unwrap().starts_with("message ")));
    assert!(entries.last().unwrap()["text"].as_str().unwrap().starts_with(&format!("message {} ", i - 1)));
    assert!(entries.len() < i / 2 + 2, "read only the recent window: {} of {i}", entries.len());
    // Lines appended later still arrive.
    std::fs::OpenOptions::new().append(true).open(&file).unwrap().write_all(line(i).as_bytes()).unwrap();
    let more = chats.transcript(id, t["rev"].as_u64().unwrap()).unwrap();
    assert!(more["entries"][0]["text"].as_str().unwrap().starts_with(&format!("message {i} ")));
}

#[test]
fn claude_session_history_reads_the_file_tails_it_and_replies_without_duplicates() {
    // The reply resumes the session and, like the CLI, appends its turn to the same file.
    let reply = r##"read first
echo "$@" > "$0.args"
echo '{"type":"user","uuid":"u3","message":{"role":"user","content":"more"}}' >> "$(dirname "$0")/../hist-1.jsonl"
echo '{"type":"system","subtype":"init","session_id":"hist-1"}'
echo '{"type":"assistant","message":{"id":"m9","content":[{"type":"text","text":"Sure"}]}}'
echo '{"type":"result","subtype":"success","is_error":false,"session_id":"hist-1"}'"##;
    let (tools, root) = fixture("history", &[("claude", reply)]);
    let file = root.join("hist-1.jsonl");
    std::fs::write(&file, [
        r#"{"type":"user","uuid":"u1","message":{"role":"user","content":"fix the bug"}}"#,
        r#"{"type":"user","uuid":"m","isMeta":true,"message":{"role":"user","content":"meta"}}"#,
        r#"{"type":"user","uuid":"c","message":{"role":"user","content":"<command-name>/clear</command-name>"}}"#,
        r#"{"type":"assistant","uuid":"a1","message":{"id":"m1","content":[{"type":"thinking","thinking":"hm"}]}}"#,
        r#"{"type":"assistant","uuid":"a2","message":{"id":"m1","content":[{"type":"text","text":"Looking"}]}}"#,
        r#"{"type":"assistant","uuid":"a3","message":{"id":"m1","content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}]}}"#,
        r#"{"type":"user","uuid":"u2","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"a.rs"}]}}"#,
        r#"{"type":"assistant","uuid":"s1","isSidechain":true,"message":{"id":"m2","content":[{"type":"text","text":"subagent"}]}}"#,
        r##"{"type":"assistant","uuid":"a4","message":{"id":"m3","content":[{"type":"tool_use","id":"t2","name":"ExitPlanMode","input":{"plan":"# Plan"}}]}}"##,
        "",
    ].join("\n")).unwrap();
    let chats = Chats::default();
    let (cwd, path) = (root.to_str().unwrap(), file.to_str().unwrap());
    let id = chats.open_history("claude", cwd, "hist-1", path).unwrap();
    assert_eq!(chats.open_history("claude", cwd, "hist-1", path).unwrap(), id, "one view per session");
    assert!(chats.list().as_array().unwrap().is_empty(), "history views are not island chats");
    let t = chats.transcript(id, 0).unwrap();
    assert_eq!(kinds(&t), ["user", "assistant", "tool", "tool", "plan"]);
    assert_eq!(t["entries"][2]["output"], "a.rs");
    assert_eq!((t["plans"][0]["markdown"].as_str(), t["plans"][0]["status"].as_str()), (Some("# Plan"), Some("proposed")));

    // Live tail: a half-written line waits for its newline.
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new().append(true).open(&file).unwrap();
    write!(f, r#"{{"type":"assistant","uuid":"a5","message":{{"id":"m4","content":[{{"type":"text","text":"Done"}}]}}}}"#).unwrap();
    assert_eq!(kinds(&chats.transcript(id, 0).unwrap()).len(), 5);
    writeln!(f).unwrap();
    assert_eq!(chats.transcript(id, 0).unwrap()["entries"][5]["text"], "Done");

    chats.send(&tools, id, "more", vec![], Settings::default()).unwrap();
    let t = wait_for(&chats, id, "idle");
    assert_eq!(kinds(&t), ["user", "assistant", "tool", "tool", "plan", "assistant", "user", "assistant"], "the reply's own file line is not read twice");
    assert!(std::fs::read_to_string(root.join("bin/claude.args")).unwrap().contains("--resume hist-1"));
    assert!(chats.request_handoff(id, "terminal").is_err());
}

#[test]
fn codex_rollout_history_becomes_messages_tool_rows_and_plans() {
    let (_, root) = fixture("codex-history", &[]);
    let file = root.join("rollout.jsonl");
    let item = |i: &str| format!(r#"{{"type":"event_msg","payload":{{"type":"item_completed","item":{i}}}}}"#);
    std::fs::write(&file, [
        r#"{"type":"session_meta","payload":{"id":"th"}}"#.to_string(),
        r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"AGENTS.md"}]}}"#.into(),
        item(r#"{"type":"UserMessage","id":"1","content":[{"type":"text","text":"hi"}]}"#),
        item(r#"{"type":"Reasoning","id":"2"}"#),
        item(r#"{"type":"AgentMessage","id":"3","content":[{"type":"Text","text":"Hello"}]}"#),
        item(r#"{"type":"CommandExecution","id":"4","command":["/bin/zsh","-lc","ls"],"aggregated_output":"x","exit_code":1}"#),
        item(r#"{"type":"FileChange","id":"5","changes":{"/a.rs":{"type":"add"}},"status":"completed"}"#),
        item(r#"{"type":"McpToolCall","id":"6","tool":"js","arguments":{"code":"1"},"status":"completed","result":{"content":[{"type":"text","text":"ok"}]}}"#),
        item(r##"{"type":"Plan","id":"7","text":"# Codex plan"}"##),
        r#"{"type":"event_msg","payload":{"type":"user_message","message":"old style"}}"#.into(),
        String::new(),
    ].join("\n")).unwrap();
    let chats = Chats::default();
    let id = chats.open_history("codex", root.to_str().unwrap(), "th", file.to_str().unwrap()).unwrap();
    let t = chats.transcript(id, 0).unwrap();
    assert_eq!(kinds(&t), ["user", "assistant", "tool", "tool", "tool", "plan", "user"]);
    let e = t["entries"].as_array().unwrap();
    assert_eq!((e[2]["input"].as_str(), e[2]["status"].as_str()), (Some("ls"), Some("error")));
    assert_eq!((e[3]["input"].as_str(), e[4]["output"].as_str()), (Some("/a.rs"), Some("ok")));
    assert_eq!(t["plans"][0]["markdown"], "# Codex plan");
}

#[test]
fn missing_history_file_says_so() {
    let chats = Chats::default();
    let id = chats.open_history("claude", "/tmp", "gone", "/nonexistent/gone.jsonl").unwrap();
    let t = chats.transcript(id, 0).unwrap();
    assert_eq!(t["entries"][0]["text"], "History not available.");
    assert!(chats.open_history("claude", "/tmp", "x", "/etc/passwd").is_err());
}

#[test]
fn unchanged_plans_question_and_list_are_not_resent() {
    let script = r##"echo '{"type":"result","subtype":"success","is_error":false,"session_id":"quiet"}'"##;
    let (tools, root) = fixture("quiet-pulls", &[("claude", script)]);
    let chats = Chats::default();
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "hi", vec![], Settings::default()).unwrap();
    wait_for(&chats, id, "idle");

    let full = chats.transcript_since(id, 0, None).unwrap();
    assert!(full["plans"].is_array());
    let meta = full["metaRevision"].as_str().unwrap().to_string();
    let again = chats.transcript_since(id, 0, Some(&meta)).unwrap();
    for key in ["plans", "question", "approval"] { assert!(again.get(key).is_none(), "{key} was re-sent") }
    assert_eq!(again["metaRevision"], full["metaRevision"]);
    // A stale revision gets everything again.
    assert!(chats.transcript_since(id, 0, Some("stale")).unwrap()["plans"].is_array());

    let list = chats.list_since(None);
    let revision = list["revision"].as_str().unwrap().to_string();
    assert_eq!(list["chats"].as_array().unwrap().len(), 1);
    assert!(chats.list_since(Some(&revision)).is_null());
    chats.delete(id);
    assert_ne!(chats.list_since(Some(&revision))["chats"].as_array().unwrap().len(), 1);
}

/// Reports `$0.commands` (default `compact context`) as the init line's slash commands.
const CLAUDE_COMMANDS: &str = r#"read first
list=$(cat "$0.commands" 2>/dev/null || echo '"compact","context"')
echo '{"type":"system","subtype":"init","session_id":"cmd","slash_commands":['"$list"']}'
echo '{"type":"result","subtype":"success","is_error":false,"session_id":"cmd"}'"#;

#[test]
fn the_slash_menu_lists_claudes_commands_per_folder_across_restarts() {
    let (tools, root) = fixture("commands", &[("claude", CLAUDE_COMMANDS)]);
    let (a, b) = (root.join("a"), root.join("b"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    let support = root.join("support");
    std::fs::create_dir_all(&support).unwrap();
    let chats = Chats::new(&support);
    assert!(chats.commands("claude", a.to_str().unwrap()).is_empty(), "nothing seen yet");

    let id = chats.start(&tools, "claude", a.to_str().unwrap(), "hi", vec![], Settings::default()).unwrap();
    wait_for(&chats, id, "idle");
    assert_eq!(chats.commands("claude", a.to_str().unwrap()), ["compact", "context"]);
    assert!(chats.commands("codex", a.to_str().unwrap()).is_empty());

    std::fs::write(root.join("bin/claude.commands"), r#""compact","pstack:arena""#).unwrap();
    let id = chats.start(&tools, "claude", b.to_str().unwrap(), "hi", vec![], Settings::default()).unwrap();
    wait_for(&chats, id, "idle");

    let restarted = Chats::new(&support);
    assert_eq!(restarted.commands("claude", a.to_str().unwrap()), ["compact", "context"]);
    assert_eq!(restarted.commands("claude", b.to_str().unwrap()), ["compact", "pstack:arena"]);
    assert_eq!(restarted.commands("claude", "/never/opened"), ["compact", "pstack:arena"], "an unseen folder gets the latest list");
}

#[test]
fn the_commands_file_is_written_only_when_a_folders_list_changes() {
    let (tools, root) = fixture("commands-write", &[("claude", CLAUDE_COMMANDS)]);
    let support = root.join("support");
    std::fs::create_dir_all(&support).unwrap();
    let file = support.join("claude-commands.json");
    let chats = Chats::new(&support);
    let id = chats.start(&tools, "claude", root.to_str().unwrap(), "hi", vec![], Settings::default()).unwrap();
    wait_for(&chats, id, "idle");
    assert!(file.exists());

    std::fs::remove_file(&file).unwrap();
    chats.send(&tools, id, "again", vec![], Settings::default()).unwrap();
    wait_for(&chats, id, "idle");
    assert!(!file.exists(), "an unchanged list is not rewritten");

    std::fs::write(root.join("bin/claude.commands"), r#""compact""#).unwrap();
    chats.send(&tools, id, "again", vec![], Settings::default()).unwrap();
    wait_for(&chats, id, "idle");
    assert!(std::fs::read_to_string(&file).unwrap().contains("compact"));
    assert_eq!(Chats::new(&support).commands("claude", root.to_str().unwrap()), ["compact"]);
}
