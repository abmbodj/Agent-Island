//! Chats started from the panel's composer: one headless agent process per turn (Claude Code or Codex),
//! its JSON event stream folded into an in-memory transcript the UI pulls by revision.
//! A follow-up turn resumes the agent's own session; Stop kills the turn's process group.
use crate::pr::Tools;
use crate::plan::PlanBook;
use crate::chat_codex as codex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};

const OUTPUT_LIMIT: usize = 4_000;
const STDERR_LIMIT: usize = 600;
const QUEUED_MESSAGE_LIMIT: usize = 5;
const QUEUE_BYTES_LIMIT: usize = 4 * 1024 * 1024;
const SIGNED_OUT: &str = "Claude Code is signed out. Sign in to pick up where you left off.";

/// A pasted or uploaded image, base64 as the Messages API takes it.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Image {
    pub media_type: String,
    pub data: String,
}

const IMAGE_TYPES: &[&str] = &["image/png", "image/jpeg", "image/gif", "image/webp"];
const IMAGES_LIMIT: usize = 24_000_000;

fn check_images(agent: &str, images: &[Image]) -> Result<(), String> {
    if images.is_empty() { return Ok(()) }
    // ponytail: codex exec takes images as -i files; only Claude gets pasted images for now.
    if agent != "claude" { return Err("Images are only available for Claude.".into()) }
    if images.iter().any(|i| !IMAGE_TYPES.contains(&i.media_type.as_str())) { return Err("Use a PNG, JPEG, GIF or WebP image.".into()) }
    if images.iter().map(|i| i.data.len()).sum::<usize>() > IMAGES_LIMIT { return Err("Those images are too large.".into()) }
    Ok(())
}

/// One turn's choices. None means Default: no flag, so the CLI's own config decides.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Claude permission mode or Codex sandbox; Codex treats None as workspace-write.
    pub mode: Option<String>,
    #[serde(default)]
    pub fast: bool,
    /// The model's display name, for transcript captions only.
    pub name: Option<String>,
    /// Claude: Ultracode (standing dynamic-workflow orchestration at any effort level).
    #[serde(default)]
    pub ultracode: bool,
}

impl Settings {
    /// Refuse anything a CLI could read as another flag. Modes are whatever the installed CLI lists in its
    /// help (they change between releases), so only their shape is checked here, plus the few the island
    /// can never serve; the CLI rejects the rest.
    pub fn validate(&self, agent: &str) -> Result<(), String> {
        for v in [&self.model, &self.effort].into_iter().flatten() {
            if v.is_empty() || v.starts_with('-') || v.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '\\') {
                return Err(format!("\"{v}\" is not a valid model or effort."));
            }
        }
        let mode_shape = |m: &str| m.starts_with(|c: char| c.is_ascii_alphabetic())
            && m.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if let Some(m) = self.mode.as_deref().filter(|m| !mode_shape(m) || !crate::options::servable(agent, m)) {
            return Err(format!("\"{m}\" is not a mode the island can run {agent} in."));
        }
        if (self.fast || self.ultracode) && agent != "claude" {
            return Err("Fast mode and Ultracode are only available for Claude.".into());
        }
        Ok(())
    }

    /// The CLI flags for these choices, placed before any resume arguments and the prompt.
    pub fn args(&self, agent: &str) -> Vec<String> {
        let mut a: Vec<String> = Vec::new();
        let mut flag = |f: &str, v: String| {
            a.push(f.into());
            a.push(v);
        };
        if agent == "claude" {
            if let Some(m) = &self.model { flag("--model", m.clone()) }
            if let Some(e) = &self.effort { flag("--effort", e.clone()) }
            if let Some(p) = &self.mode { flag("--permission-mode", p.clone()) }
            // One --settings layer carries both, so neither replaces the other.
            let mut extra = serde_json::Map::new();
            if self.fast { extra.insert("fastMode".into(), true.into()); }
            if self.ultracode { extra.insert("ultracode".into(), true.into()); }
            if !extra.is_empty() { flag("--settings", Value::Object(extra).to_string()) }
        } else {
            if let Some(m) = &self.model { flag("-m", m.clone()) }
            if let Some(e) = &self.effort { flag("-c", format!("model_reasoning_effort=\"{e}\"")) }
            // ponytail: codex exec can't ask for approval, so it defaults to the working-directory sandbox.
            flag("-s", self.mode.clone().unwrap_or_else(|| "workspace-write".into()));
        }
        a
    }

    /// "Plan · Opus 5.5 · High · Fast": the non-default choices, for the transcript.
    pub fn caption(&self) -> String {
        let mode = self.mode.as_deref().map(|m| match m {
            // ponytail: mirrors TurnLabels.known in Chat.swift; keep both in step.
            "plan" => "Plan",
            "acceptEdits" => "Accept edits",
            "auto" => "Auto",
            "bypassPermissions" => "Bypass permissions",
            "read-only" => "Read-only",
            "workspace-write" => "Workspace write",
            "danger-full-access" => "Full access",
            other => other,
        }.to_string());
        let model = self.name.clone().or_else(|| self.model.clone());
        // ponytail: effort labels are duplicated in Swift's TurnLabels.effort; keep both in step.
        let effort = self.effort.as_deref().map(|e| if e == "xhigh" { "Extra high".to_string() } else {
            let mut c = e.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        });
        let fast = self.fast.then(|| "Fast".to_string());
        let ultracode = self.ultracode.then(|| "Ultracode".to_string());
        [mode, model, effort, fast, ultracode].into_iter().flatten().collect::<Vec<_>>().join(" · ")
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// "user", "assistant", "tool", "error" or "notice".
    pub kind: &'static str,
    pub text: String,
    /// Tool rows: the tool's name, a one-line input summary, its output and "running" | "done" | "error".
    pub name: String,
    pub input: String,
    pub output: String,
    pub status: &'static str,
    /// Shell rows: the whole command, where `input` keeps only a one-line summary.
    pub command: String,
    /// User rows: the settings this turn ran with, when they changed (empty otherwise).
    pub caption: String,
    /// User rows: how many images went with the message.
    pub images: usize,
    /// Edit/MultiEdit/Write rows: lines the change adds and removes.
    pub added: usize,
    pub removed: usize,
    /// Tool rows that hand work to another agent: what the provider has reported about that work.
    pub task: Option<Delegation>,
    pub rev: u64,
    #[serde(skip)]
    key: String,
}

/// A delegated task. `state` is only what the provider reported, never inferred from the spawn call alone.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Delegation {
    pub title: String,
    /// The subagent type Claude named, or the agent path Codex reported; empty when neither did.
    pub agent: String,
    pub prompt: String,
    /// "running" | "launched" (spawn confirmed, task still going) | "completed" | "failed" | "interrupted".
    pub state: &'static str,
    pub result: String,
    #[serde(skip)]
    background: bool,
}

impl Delegation {
    fn new(state: &'static str) -> Self {
        Delegation { title: String::new(), agent: String::new(), prompt: String::new(), state, result: String::new(), background: false }
    }
}

/// Claude's delegation tool, named `Task` before it became `Agent`.
fn is_claude_delegation(name: &str) -> bool { matches!(name, "Agent" | "Task") }

/// "/root/activity_standards_review" reads as "Activity standards review".
fn title_from_path(path: &str) -> String {
    let leaf = path.rsplit('/').next().unwrap_or(path).replace(['_', '-'], " ");
    let mut c = leaf.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// The text between `<name>` and `</name>`, for the few tags of a Claude task notification.
fn tag<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let (open, close) = (format!("<{name}>"), format!("</{name}>"));
    let start = text.find(&open)? + open.len();
    let end = start + text[start..].find(&close)?;
    Some(text[start..end].trim())
}

impl Entry {
    fn new(kind: &'static str, text: &str) -> Self {
        Entry { kind, text: text.into(), name: String::new(), input: String::new(), output: String::new(), status: "done", command: String::new(), caption: String::new(), images: 0, added: 0, removed: 0, task: None, rev: 0, key: String::new() }
    }
}

#[derive(Debug, Default)]
pub struct Transcript {
    entries: Vec<Entry>,
    /// Entry position by key (a message block or tool call id). Keys are set before an entry is pushed and entries
    /// are never removed, so the first index for a key never moves; looking it up stays constant-time on long histories.
    keys: HashMap<String, usize>,
    rev: u64,
    pub session_id: Option<String>,
    /// The Claude message currently streaming, to key its text blocks.
    msg: String,
    /// Codex item IDs restart in each exec subprocess, even when resuming a session.
    turn: u64,
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_string() } else { s.chars().take(n).collect::<String>() + "…" }
}

/// One line for a collapsed tool row: the field a human would recognise.
/// A short fingerprint of a value's JSON, for callers to say "send it only if it changed".
fn revision_of(v: &Value) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.to_string().hash(&mut h);
    h.finish().to_string()
}

fn summarize(input: &Value) -> String {
    for k in ["command", "file_path", "path", "pattern", "url", "query", "description"] {
        if let Some(s) = input[k].as_str() {
            return truncate(s, 200);
        }
    }
    if input.is_null() { String::new() } else { truncate(&input.to_string(), 200) }
}

fn result_text(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

impl Transcript {
    fn touch(&mut self, i: usize) -> &mut Entry {
        self.rev += 1;
        self.entries[i].rev = self.rev;
        &mut self.entries[i]
    }

    fn push(&mut self, mut e: Entry) -> usize {
        self.rev += 1;
        e.rev = self.rev;
        let i = self.entries.len();
        if !e.key.is_empty() { self.keys.entry(e.key.clone()).or_insert(i); }
        self.entries.push(e);
        i
    }

    fn find(&self, key: &str) -> Option<usize> {
        self.keys.get(key).copied()
    }

    pub fn user(&mut self, text: &str, caption: String, images: usize) {
        let mut e = Entry::new("user", text);
        e.caption = caption;
        e.images = images;
        self.push(e);
    }

    pub fn error(&mut self, text: &str) {
        if self.entries.last().is_some_and(|e| e.kind == "error" && e.text == text) {
            return; // codex reports a failure as both `error` and `turn.failed`
        }
        self.push(Entry::new("error", text));
    }

    /// An error row the UI offers a Sign in button on.
    fn signed_out(&mut self, text: &str) {
        let mut e = Entry::new("error", text);
        e.status = "signedOut";
        self.push(e);
    }

    fn is_signed_out(&self) -> bool { self.entries.last().is_some_and(|e| e.status == "signedOut") }

    pub fn notice(&mut self, text: &str) {
        self.push(Entry::new("notice", text));
    }

    fn set_text(&mut self, key: String, text: &str, append: bool) {
        let i = self.find(&key).unwrap_or_else(|| {
            let mut e = Entry::new("assistant", "");
            e.key = key;
            self.push(e)
        });
        let e = self.touch(i);
        if append { e.text.push_str(text) } else { e.text = text.into() }
    }

    fn tool(&mut self, id: &str, name: &str, input: &Value) {
        let i = self.find(id).unwrap_or_else(|| {
            let mut e = Entry::new("tool", "");
            e.key = id.into();
            e.status = "running";
            self.push(e)
        });
        let e = self.touch(i);
        e.name = name.into();
        e.input = summarize(input);
        if let Some(c) = input["command"].as_str() { e.command = truncate(c, OUTPUT_LIMIT) }
        if is_claude_delegation(name) {
            let t = e.task.get_or_insert_with(|| Delegation::new("running"));
            if let Some(d) = input["description"].as_str().or(input["prompt"].as_str()) {
                t.title = truncate(d.lines().next().unwrap_or_default(), 120);
            }
            if let Some(a) = input["subagent_type"].as_str() { t.agent = a.into() }
            if let Some(p) = input["prompt"].as_str() { t.prompt = truncate(p, OUTPUT_LIMIT) }
            t.background |= input["run_in_background"] == true;
        }
        // Count once, from the full input, before the tool runs (Write diffs against the file on disk).
        if e.added + e.removed == 0 && !input.is_null() {
            if let Some(d) = crate::diff::preview(name, input) {
                (e.added, e.removed) = (d.added, d.removed);
            }
        }
    }

    fn tool_result(&mut self, id: &str, output: &str, failed: bool) {
        if let Some(i) = self.find(id) {
            let e = self.touch(i);
            e.output = truncate(output, OUTPUT_LIMIT);
            e.status = if failed { "error" } else { "done" };
            if let Some(t) = e.task.as_mut() {
                // A synchronous Agent call returns the delegate's own report, so its result is the completion.
                // A background launch only confirms the spawn; its notification reports the end.
                if failed {
                    (t.state, t.result) = ("failed", e.output.clone());
                } else if t.background || output.starts_with("Async agent launched") {
                    t.state = "launched";
                } else {
                    (t.state, t.result) = ("completed", e.output.clone());
                }
            }
        }
    }

    /// A background Claude task reported how it ended, in a queued `<task-notification>`.
    fn task_notification(&mut self, text: &str) {
        let (Some(id), Some(status)) = (tag(text, "tool-use-id"), tag(text, "status")) else { return };
        let Some(i) = self.find(id).filter(|&i| self.entries[i].task.is_some()) else { return };
        let summary = tag(text, "summary").unwrap_or_default().to_string();
        let e = self.touch(i);
        let Some(t) = e.task.as_mut() else { return };
        match status {
            "completed" => (t.state, e.status, t.result) = ("completed", "done", summary),
            "failed" | "killed" | "error" => (t.state, e.status, t.result) = ("failed", "error", summary),
            "stopped" => (t.state, e.status, t.result) = ("interrupted", "error", summary),
            _ => {}
        }
    }

    /// A Codex subagent as the provider reports it, keyed by its thread so start and end land on one row.
    /// `kind` is "started", "interacted", "interrupted" or "completed" (a SubAgentActivity), or an agent status.
    fn subagent(&mut self, thread: &str, path: &str, kind: &str, result: &str) {
        let state = match kind {
            "started" | "running" | "pendingInit" | "pending_init" => "running",
            "completed" => "completed",
            "interrupted" => "interrupted",
            "errored" | "failed" | "notFound" | "not_found" => "failed",
            _ => return,
        };
        let key = format!("agent:{thread}");
        let i = self.find(&key).unwrap_or_else(|| {
            let mut e = Entry::new("tool", "");
            e.key = key;
            e.name = "subagent".into();
            e.task = Some(Delegation::new("running"));
            self.push(e)
        });
        let e = self.touch(i);
        let Some(t) = e.task.as_mut() else { return };
        if t.state == "completed" && state == "running" { return }
        if !path.is_empty() {
            t.title = title_from_path(path);
            t.agent = path.into();
            e.input = path.into();
        }
        if !result.is_empty() { t.result = truncate(result, OUTPUT_LIMIT) }
        t.state = state;
        e.status = match state { "running" => "running", "completed" => "done", _ => "error" };
    }

    /// Fold one line of `claude -p --output-format stream-json --include-partial-messages`.
    /// Returns true when the turn's final `result` arrived.
    pub fn apply_claude(&mut self, v: &Value) -> bool {
        match v["type"].as_str() {
            Some("system") if v["subtype"] == "init" => self.session_id = v["session_id"].as_str().map(str::to_string),
            Some("stream_event") => {
                let e = &v["event"];
                match e["type"].as_str() {
                    Some("message_start") => self.msg = e["message"]["id"].as_str().unwrap_or_default().to_string(),
                    Some("content_block_start") if e["content_block"]["type"] == "text" => {
                        self.set_text(format!("{}:{}", self.msg, e["index"]), "", false)
                    }
                    Some("content_block_delta") if e["delta"]["type"] == "text_delta" => {
                        self.set_text(format!("{}:{}", self.msg, e["index"]), e["delta"]["text"].as_str().unwrap_or_default(), true)
                    }
                    Some("content_block_start") if e["content_block"]["type"] == "tool_use" => {
                        let b = &e["content_block"];
                        self.tool(b["id"].as_str().unwrap_or_default(), b["name"].as_str().unwrap_or_default(), &Value::Null)
                    }
                    _ => {}
                }
            }
            Some("assistant") => {
                let m = &v["message"];
                let id = m["id"].as_str().unwrap_or_default().to_string();
                // Streamed text is keyed by the stream's block index, which this event's array position
                // doesn't match (thinking blocks); so when the stream already built the message, skip its text.
                let streamed = self.entries.iter().any(|e| e.key.starts_with(&format!("{id}:")));
                for b in m["content"].as_array().into_iter().flatten() {
                    match b["type"].as_str() {
                        Some("text") if !streamed => {
                            let n = self.entries.iter().filter(|e| e.key.starts_with(&format!("{id}:"))).count();
                            self.set_text(format!("{id}:{n}"), b["text"].as_str().unwrap_or_default(), false)
                        }
                        Some("tool_use") => self.tool(b["id"].as_str().unwrap_or_default(), b["name"].as_str().unwrap_or_default(), &b["input"]),
                        _ => {}
                    }
                }
            }
            Some("user") => {
                for b in v["message"]["content"].as_array().into_iter().flatten() {
                    if b["type"] == "tool_result" {
                        self.tool_result(b["tool_use_id"].as_str().unwrap_or_default(), &result_text(&b["content"]), b["is_error"] == true);
                    }
                }
            }
            // ponytail: Claude's SDK task_notification event; not yet seen in a live island run.
            Some("system") if v["subtype"] == "task_notification" => {
                let note = format!("<tool-use-id>{}</tool-use-id><status>{}</status><summary>{}</summary>",
                    v["tool_use_id"].as_str().unwrap_or_default(), v["status"].as_str().unwrap_or_default(), v["summary"].as_str().unwrap_or_default());
                self.task_notification(&note);
            }
            Some("result") => {
                if let Some(s) = v["session_id"].as_str() {
                    self.session_id = Some(s.into());
                }
                if v["is_error"] == true {
                    let raw = v["result"].as_str().or(v["subtype"].as_str()).unwrap_or("The agent stopped with an error.");
                    let signed_out = raw.contains("Failed to authenticate") || raw.contains("/login") || raw.contains("OAuth");
                    let why = if signed_out { SIGNED_OUT } else { raw };
                    // The CLI also echoes the failure as an assistant message; turn that into the one error row.
                    match self.entries.iter().rposition(|e| e.kind == "assistant") {
                        Some(i) if self.entries[i].text.trim() == raw.trim() => {
                            let e = self.touch(i);
                            e.kind = "error";
                            e.text = why.into();
                            if signed_out { e.status = "signedOut" }
                        }
                        _ if signed_out => self.signed_out(why),
                        _ => self.error(why),
                    }
                }
                return true;
            }
            _ => {}
        }
        false
    }

    /// Fold a normalized Codex event. The app-server client asks for whole items.
    pub fn apply_codex(&mut self, v: &Value) -> bool {
        let item = &v["item"];
        let key = format!("codex:{}:{}", self.turn, item["id"].as_str().unwrap_or_default());
        let id = key.as_str();
        match (v["type"].as_str(), item["type"].as_str()) {
            (Some("thread.started"), _) => self.session_id = v["thread_id"].as_str().map(str::to_string),
            (Some("item.completed"), Some("agent_message")) => self.set_text(id.into(), item["text"].as_str().unwrap_or_default(), false),
            (Some("item.started"), Some("command_execution")) => self.tool(id, "shell", &json!({"command": item["command"]})),
            (Some("item.completed"), Some("command_execution")) => {
                self.tool(id, "shell", &json!({"command": item["command"]}));
                let failed = item["exit_code"].as_i64().is_some_and(|c| c != 0) || item["status"] == "failed" || item["status"] == "declined";
                self.tool_result(id, item["aggregated_output"].as_str().unwrap_or_default(), failed);
            }
            (Some("item.completed"), Some("file_change")) => {
                let paths: Vec<&str> = item["changes"].as_array().into_iter().flatten().filter_map(|c| c["path"].as_str()).collect();
                self.tool(id, "edit", &json!({"path": paths.join(", ")}));
                self.tool_result(id, "", item["status"] == "failed");
            }
            (Some("item.started" | "item.completed"), Some("collab_tool_call" | "collabAgentToolCall")) => {
                // ponytail: shape follows Codex's app-server CollabAgentToolCall; not yet seen in a live `exec --json` run.
                let failed = item["status"] == "failed";
                let (threads, states) = if item["receiver_thread_ids"].is_array() { ("receiver_thread_ids", "agents_states") } else { ("receiverThreadIds", "agentsStates") };
                for thread in item[threads].as_array().into_iter().flatten().filter_map(Value::as_str) {
                    let state = &item[states][thread];
                    let reported = state["status"].as_str().unwrap_or(if failed { "failed" } else { "running" });
                    self.subagent(thread, "", reported, state["message"].as_str().unwrap_or_default());
                    if let Some(p) = item["prompt"].as_str().filter(|_| item["tool"] == "spawn_agent") {
                        if let Some(t) = self.find(&format!("agent:{thread}")).and_then(|i| self.entries[i].task.as_mut()) {
                            if t.prompt.is_empty() { t.prompt = truncate(p, OUTPUT_LIMIT) }
                            if t.title.is_empty() { t.title = truncate(p.lines().next().unwrap_or_default(), 120) }
                        }
                    }
                }
            }
            (Some("turn.failed"), _) => self.error(v["error"]["message"].as_str().unwrap_or("The turn failed.")),
            (Some("error"), _) => self.error(v["message"].as_str().unwrap_or("The agent reported an error.")),
            _ => {}
        }
        matches!(v["type"].as_str(), Some("turn.completed" | "turn.failed" | "turn.interrupted"))
    }

    /// Fold one line of a session's own transcript file (Claude's `.jsonl`, Codex's rollout).
    /// Main thread only. Returns a proposed plan's markdown, for the caller to place.
    fn apply_file(&mut self, agent: &str, v: &Value) -> Option<String> {
        if agent == "claude" { self.apply_claude_file(v) } else { self.apply_codex_file(v) }
    }

    fn apply_claude_file(&mut self, v: &Value) -> Option<String> {
        if v["isSidechain"] == true || v["isMeta"] == true { return None }
        let m = &v["message"];
        let uuid = v["uuid"].as_str().unwrap_or_default();
        let blocks: Vec<Value> = match &m["content"] {
            Value::String(t) => vec![json!({"type": "text", "text": t})],
            Value::Array(a) => a.clone(),
            _ => return None,
        };
        let mut plan = None;
        match v["type"].as_str() {
            Some("user") => {
                // Slash-command wrappers and injected notices aren't something the user typed.
                let wrapper = |t: &str| ["<command-", "<local-command", "<task-notification", "<system-reminder", "<bash-", "Caveat:"].iter().any(|w| t.trim_start().starts_with(w));
                let text: Vec<&str> = blocks.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).filter(|t| !wrapper(t)).collect();
                let images = blocks.iter().filter(|b| b["type"] == "image").count();
                for t in blocks.iter().filter_map(|b| b["text"].as_str()).filter(|t| t.trim_start().starts_with("<task-notification")) { self.task_notification(t) }
                if !text.is_empty() || images > 0 { self.user(&text.join("\n\n"), String::new(), images) }
                for b in blocks.iter().filter(|b| b["type"] == "tool_result") {
                    self.tool_result(b["tool_use_id"].as_str().unwrap_or_default(), &result_text(&b["content"]), b["is_error"] == true);
                }
            }
            Some("assistant") => {
                for (i, b) in blocks.iter().enumerate() {
                    match b["type"].as_str() {
                        Some("text") => self.set_text(format!("file:{uuid}:{i}"), b["text"].as_str().unwrap_or_default(), false),
                        Some("tool_use") => {
                            self.tool(b["id"].as_str().unwrap_or_default(), b["name"].as_str().unwrap_or_default(), &b["input"]);
                            if b["name"] == "ExitPlanMode" { plan = b["input"]["plan"].as_str().map(str::to_string) }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        plan
    }

    fn apply_codex_file(&mut self, v: &Value) -> Option<String> {
        let p = &v["payload"];
        if v["type"] != "event_msg" { return None }
        let joined = |c: &Value| c.as_array().into_iter().flatten().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n");
        match p["type"].as_str() {
            // Older rollouts carry plain message events instead of items.
            Some("user_message") => self.user(p["message"].as_str().unwrap_or_default(), String::new(), 0),
            Some("agent_message") => { self.push(Entry::new("assistant", p["message"].as_str().unwrap_or_default())); }
            Some("item_completed") => {
                let it = &p["item"];
                let key = format!("file:{}", it["id"].as_str().unwrap_or_default());
                match it["type"].as_str() {
                    Some("UserMessage") => {
                        let images = it["content"].as_array().into_iter().flatten().filter(|b| b["type"] != "text").count();
                        self.user(&joined(&it["content"]), String::new(), images)
                    }
                    Some("AgentMessage") => self.set_text(key, &joined(&it["content"]), false),
                    Some("CommandExecution") => {
                        // The command is argv, e.g. ["/bin/zsh", "-lc", "<script>"]; the script is what a human recognises.
                        let cmd = match &it["command"] { Value::Array(a) => a.last().cloned().unwrap_or_default(), c => c.clone() };
                        self.tool(&key, "shell", &json!({"command": cmd}));
                        self.tool_result(&key, it["aggregated_output"].as_str().unwrap_or_default(), it["exit_code"].as_i64().is_some_and(|c| c != 0));
                    }
                    Some("FileChange") => {
                        let paths: Vec<&str> = it["changes"].as_object().into_iter().flatten().map(|(k, _)| k.as_str()).collect();
                        self.tool(&key, "edit", &json!({"path": paths.join(", ")}));
                        self.tool_result(&key, it["stdout"].as_str().unwrap_or_default(), it["status"] == "failed");
                    }
                    Some("McpToolCall") => {
                        self.tool(&key, it["tool"].as_str().unwrap_or("tool"), &it["arguments"]);
                        self.tool_result(&key, &result_text(&it["result"]["content"]), it["status"] == "failed");
                    }
                    Some("SubAgentActivity") => {
                        self.subagent(it["agent_thread_id"].as_str().unwrap_or_default(), it["agent_path"].as_str().unwrap_or_default(), it["kind"].as_str().unwrap_or_default(), "")
                    }
                    Some("Plan") => return it["text"].as_str().map(str::to_string),
                    _ => {}
                }
            }
            _ => {}
        }
        None
    }

    fn since(&self, rev: u64) -> Vec<(usize, Entry)> {
        if rev >= self.rev { return Vec::new(); }
        self.entries.iter().enumerate()
            .filter(|(_, entry)| entry.rev > rev)
            .map(|(index, entry)| (index, entry.clone()))
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Status {
    Running,
    Idle,
    Failed,
}

impl Status {
    fn name(self) -> &'static str {
        match self {
            Status::Running => "running",
            Status::Idle => "idle",
            Status::Failed => "failed",
        }
    }
}

#[derive(Clone, Serialize)]
struct Handoff {
    token: u64,
    target: String,
    status: &'static str,
    #[serde(skip)]
    reopened: bool,
    /// The destination it was already open in, when this attempt reopens it somewhere else.
    #[serde(skip)]
    previous: Option<String>,
}

struct State {
    transcript: Transcript,
    plans: PlanBook,
    planning_start: Option<usize>,
    native_plan: Option<String>,
    previous_mode: Option<String>,
    status: Status,
    error: Option<String>,
    pid: Option<i32>,
    stopping: bool,
    handoff: Option<Handoff>,
    handoff_error: Option<String>,
    handoff_token: u64,
    last: Option<Settings>,
    /// Open protocol writer for the active agent process.
    stdin: Option<Arc<Mutex<ChildStdin>>>,
    codex_turn: Option<String>,
    steering: Option<Steering>,
    steer_error: Option<String>,
    /// An AskUserQuestion waiting for the user.
    question: Option<Question>,
    /// Native approvals during a reviewed plan's implementation, without widening its mode.
    approval: Option<Permission>,
    executing_plan: bool,
    /// The last turn as asked, replayed after signing in.
    retry: Option<Retry>,
    queued: VecDeque<QueuedMessage>,
    queue_paused: bool,
    launching_queued: Option<QueuedLaunch>,
    next_message_id: u64,
    /// External sessions: their transcript file.
    history: Option<History>,
}

/// A hook-reported session's own transcript file, read into the chat view as it grows.
/// How much of a session's history file a conversation reads when it opens: the most recent 4 MB.
pub const HISTORY_WINDOW: u64 = 4 * 1024 * 1024;

struct History {
    path: PathBuf,
    offset: u64,
}

/// Fold the file's new complete lines. While our own reply turn runs its stream fills the transcript,
/// and the turn's end skips the file past what it wrote.
fn tail(g: &mut State, agent: &str) {
    if g.status == Status::Running { return }
    let Some(h) = g.history.as_mut() else { return };
    let Ok(mut f) = std::fs::File::open(&h.path) else {
        if g.transcript.entries.is_empty() { g.transcript.notice("History not available.") }
        return;
    };
    let len = f.metadata().map_or(0, |m| m.len());
    // A long history opens at its recent end: reading a 100 MB file whole takes seconds, and nobody scrolls that far.
    let skipped = h.offset == 0 && len > HISTORY_WINDOW;
    // One byte before the window, so a window that starts exactly on a line keeps that line.
    if skipped { h.offset = len - HISTORY_WINDOW - 1 }
    if len <= h.offset || f.seek(SeekFrom::Start(h.offset)).is_err() { return }
    let mut buf = Vec::new();
    if f.take(len - h.offset).read_to_end(&mut buf).is_err() { return }
    if skipped {
        g.transcript.notice("Earlier messages aren't shown here. The full conversation is in the session's history.");
        // Drop the line the window starts inside; with no line end yet, wait for one.
        let Some(start) = buf.iter().position(|&b| b == b'\n').map(|i| i + 1) else { return };
        h.offset += start as u64;
        buf.drain(..start);
    }
    let Some(end) = buf.iter().rposition(|&b| b == b'\n').map(|i| i + 1) else { return }; // a line still being written waits
    h.offset += end as u64;
    for line in buf[..end].split(|&b| b == b'\n') {
        let Ok(v) = serde_json::from_slice::<Value>(line) else { continue };
        if let Some(markdown) = g.transcript.apply_file(agent, &v) {
            let anchor = g.transcript.push(Entry::new("plan", ""));
            g.plans.record(&markdown, anchor);
        }
    }
}

struct Retry {
    text: String,
    images: Vec<Image>,
    settings: Settings,
    decision: Option<(u64, String, String)>,
}

struct QueuedMessage {
    id: u64,
    text: String,
    images: Vec<Image>,
    settings: Settings,
}

struct Steering {
    message_id: u64,
    acknowledgment: Value,
    turn_id: Option<String>,
}

struct QueuedLaunch {
    message_id: u64,
    caption: String,
    claude_uuid: Option<String>,
}

impl QueuedMessage {
    fn bytes(text: &str, images: &[Image]) -> usize {
        text.len() + images.iter().map(|image| image.data.len()).sum::<usize>()
    }

    fn summary(&self, sending: bool) -> Value {
        json!({ "id": self.id, "preview": truncate(&self.text, 160), "imageCount": self.images.len(), "sending": sending })
    }
}

fn claude_message(text: &str, images: &[Image]) -> Value {
    let mut content: Vec<Value> = images.iter().map(|i| json!({"type": "image", "source": {"type": "base64", "media_type": i.media_type, "data": i.data}})).collect();
    if !text.trim().is_empty() { content.push(json!({"type": "text", "text": text})); }
    json!({"type": "user", "message": {"role": "user", "content": content}})
}

fn message_uuid() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    if unsafe { libc::getentropy(bytes.as_mut_ptr().cast(), bytes.len()) } != 0 {
        return Err("Could not create an identifier for this follow-up.".into());
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]))
}

impl State {
    fn sending_queued(&self, message_id: u64) -> bool {
        self.steering.as_ref().is_some_and(|s| s.message_id == message_id)
            || self.launching_queued.as_ref().is_some_and(|s| s.message_id == message_id)
    }

    fn take_queued(&mut self, message_id: u64) -> Option<QueuedMessage> {
        let index = self.queued.iter().position(|message| message.id == message_id)?;
        let message = self.queued.remove(index);
        if self.queued.is_empty() { self.queue_paused = false; }
        message
    }

    fn accept_queued_launch(&mut self) {
        if let Some(launch) = self.launching_queued.take() {
            if let Some(message) = self.take_queued(launch.message_id) {
                self.plans.supersede_ready();
                self.transcript.user(&message.text, launch.caption, message.images.len());
                if self.planning_start.is_some() {
                    self.planning_start = Some(self.transcript.entries.len());
                }
            }
        }
    }

    fn acknowledge_steer(&mut self, acknowledgment: &Value, error: Option<&str>) {
        let Some(pending) = self.steering.as_ref().filter(|s| &s.acknowledgment == acknowledgment) else { return };
        let message_id = pending.message_id;
        self.steering = None;
        if let Some(error) = error {
            self.steer_error = Some(format!("Could not steer this turn: {}", truncate(error, STDERR_LIMIT)));
        } else if let Some(message) = self.take_queued(message_id) {
            self.transcript.user(&message.text, String::new(), message.images.len());
        }
    }
}

fn codex_message(g: &mut State, value: &Value, session: Option<&str>, text: &str, settings: &Settings, finished: bool) -> Result<Option<Value>, String> {
    if value.get("id").is_some() && value.get("method").is_some() {
        // The composer runs with approvalPolicy=never, as it did under codex exec.
        // Explicitly reject unsolicited RPCs so the server does not wait on an unsupported prompt.
        if let Some(stdin) = &g.stdin {
            let reply = json!({"id": value["id"], "error": {"code": -32601, "message": "Agent Island does not handle this request."}});
            codex::write(&mut *stdin.lock().unwrap_or_else(|e| e.into_inner()), &reply).map_err(|e| e.to_string())?;
        }
        return Ok(None);
    }
    match value["id"].as_u64() {
        Some(id @ (codex::INITIALIZE | codex::THREAD | codex::TURN)) => {
            if finished { return Ok(None); }
            if let Some(error) = value["error"]["message"].as_str() { return Err(error.into()); }
            let stdin = g.stdin.as_ref().ok_or("Codex closed its input before starting the turn.")?;
            let mut stdin = stdin.lock().unwrap_or_else(|e| e.into_inner());
            match id {
                codex::INITIALIZE => {
                    codex::write(&mut *stdin, &json!({"method": "initialized"})).map_err(|e| e.to_string())?;
                    codex::write(&mut *stdin, &codex::thread(session, settings)).map_err(|e| e.to_string())?;
                }
                codex::THREAD => {
                    let thread = value["result"]["thread"]["id"].as_str().ok_or("Codex did not return a thread ID.")?;
                    g.transcript.session_id = Some(thread.into());
                    codex::write(&mut *stdin, &codex::start(thread, text, settings)).map_err(|e| e.to_string())?;
                }
                _ => {
                    let turn = value["result"]["turn"]["id"].as_str().ok_or("Codex did not return a turn ID.")?;
                    g.codex_turn = Some(turn.into());
                    drop(stdin);
                    g.accept_queued_launch();
                }
            }
        }
        Some(_) => {
            let expected = g.steering.as_ref().and_then(|s| s.turn_id.as_deref());
            let error = value["error"]["message"].as_str().or_else(|| {
                (value["result"]["turnId"].as_str() != expected || expected.is_none())
                    .then_some("Codex did not acknowledge the follow-up for this turn.")
            });
            g.acknowledge_steer(&value["id"], error);
        }
        None => {
            if let Some(thread) = g.transcript.session_id.as_deref() {
                return Ok(codex::transcript_event(value, thread));
            }
        }
    }
    Ok(None)
}

struct Permission {
    request_id: String,
    tool: String,
    input: Value,
}

struct Question {
    request_id: String,
    input: Value,
}

/// Answer one of Claude's `control_request`s; a no-op once the turn's stdin is closed.
fn reply(g: &mut State, request_id: &str, body: Value) {
    if let Some(w) = &g.stdin {
        let line = json!({"type": "control_response", "response": {"subtype": "success", "request_id": request_id, "response": body}});
        let _ = codex::write(&mut *w.lock().unwrap_or_else(|e| e.into_inner()), &line);
    }
}

/// Questions and reviewed-plan implementation permissions wait for the user.
/// Plan exits are saved without authorizing execution; other permissions retain existing behavior.
fn control(g: &mut State, v: &Value) {
    if g.stopping { return; }
    if v["type"] == "control_cancel_request" {
        if g.question.as_ref().is_some_and(|q| Some(q.request_id.as_str()) == v["request_id"].as_str()) { g.question = None }
        if g.approval.as_ref().is_some_and(|a| Some(a.request_id.as_str()) == v["request_id"].as_str()) { g.approval = None }
        return;
    }
    let r = &v["request"];
    if r["subtype"] != "can_use_tool" { return }
    let id = v["request_id"].as_str().unwrap_or_default();
    // One card at a time; a second concurrent question is declined rather than lost.
    if r["tool_name"] == "ExitPlanMode" {
        if g.planning_start.is_none() {
            // An authoritative proposal can follow Claude entering Plan mode itself.
            g.previous_mode = g.last.as_ref().and_then(|s| s.mode.clone()).filter(|m| m != "plan");
            g.plans.begin();
            g.planning_start = Some(g.transcript.entries.len());
            if let Some(settings) = g.last.as_mut() { settings.mode = Some("plan".into()); }
        }
        if let Some(plan) = r["input"]["plan"].as_str() { g.native_plan = Some(plan.into()); }
        // Settle native approval without granting execution. Review happens after this process exits.
        reply(g, id, json!({"behavior": "deny", "message": "The plan is saved for review in Island. Stop here; do not implement or request approval again."}));
    } else if r["tool_name"] == "AskUserQuestion" && g.question.is_none() && g.approval.is_none() {
        g.question = Some(Question { request_id: id.into(), input: r["input"].clone() });
    } else if g.executing_plan && g.approval.is_none() && g.question.is_none() {
        g.approval = Some(Permission { request_id: id.into(), tool: r["tool_name"].as_str().unwrap_or("Tool").into(), input: r["input"].clone() });
    } else {
        let why = if r["tool_name"] == "AskUserQuestion" { "Another question is already open; ask one at a time." } else { "This chat can't ask for tool permission. Ask the user to pick a more permissive mode." };
        reply(g, id, json!({"behavior": "deny", "message": why}));
    }
}

/// How many folders' command lists the `/` menu remembers.
const COMMAND_FOLDERS: usize = 20;

/// Claude's slash commands as last seen in each folder, most recent first, for the composer's `/` menu.
/// Read from disk on first use, and written only when a folder's list changes, not on every turn.
#[derive(Default)]
struct Commands {
    file: Option<PathBuf>,
    seen: Option<Vec<Seen>>,
}

#[derive(Serialize, Deserialize)]
struct Seen {
    cwd: String,
    commands: Vec<String>,
}

impl Commands {
    fn seen(&mut self) -> &mut Vec<Seen> {
        let file = &self.file;
        self.seen.get_or_insert_with(|| file.as_ref().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default())
    }

    fn record(&mut self, cwd: &str, commands: Vec<String>) {
        let seen = self.seen();
        // A folder moving to the front is a change too: the order decides eviction and the fallback after a restart.
        let changed = match seen.iter().position(|s| s.cwd == cwd) {
            Some(i) => seen.remove(i).commands != commands || i > 0,
            None => true,
        };
        seen.insert(0, Seen { cwd: cwd.into(), commands });
        seen.truncate(COMMAND_FOLDERS);
        if !changed { return }
        let json = serde_json::to_vec(seen).unwrap_or_default();
        let Some(file) = &self.file else { return };
        let tmp = file.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, file);
        }
    }

    /// The folder's own list, else the most recently seen one: a new folder usually shares the user's commands.
    fn lookup(&mut self, cwd: &str) -> Vec<String> {
        let seen = self.seen();
        seen.iter().find(|s| s.cwd == cwd).or(seen.first()).map(|s| s.commands.clone()).unwrap_or_default()
    }
}

pub struct Chat {
    pub id: u64,
    pub agent: String,
    pub cwd: String,
    title: String,
    /// A hook-reported session's history, opened from its row: its session id. Not listed as an island chat.
    external: Option<String>,
    state: Mutex<State>,
    commands: Arc<Mutex<Commands>>,
}

impl Chat {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn summary(&self) -> Value {
        let g = self.lock();
        json!({
            "id": self.id, "agent": self.agent, "cwd": self.cwd, "title": self.title,
            "status": g.status.name(), "sessionId": g.transcript.session_id, "error": g.error,
            "needsInput": g.question.is_some() || g.approval.is_some(),
            "handoff": g.handoff, "handoffError": g.handoff_error, "settings": g.last,
        })
    }
}

#[derive(Default)]
pub struct Chats {
    list: Mutex<HashMap<u64, Arc<Chat>>>,
    next: Mutex<u64>,
    commands: Arc<Mutex<Commands>>,
}

fn command(tools: &Tools, agent: &str, cwd: &str, session: Option<&str>, settings: &Settings) -> Result<Command, String> {
    let bin: PathBuf = tools.find(agent).ok_or_else(|| format!("Could not find {agent} on this Mac."))?;
    let mut c = Command::new(&bin);
    match agent {
        "claude" => {
            // The prompt goes in on stdin (it can carry images); stdio permission prompts are what let AskUserQuestion reach us.
            c.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--replay-user-messages", "--permission-prompt-tool", "stdio"]);
            c.args(settings.args(agent));
            if let Some(s) = session {
                c.args(["--resume", s]);
            }
        }
        "codex" => {
            c.args(["app-server", "--listen", "stdio://"]);
        }
        other => return Err(format!("Unknown agent {other}")),
    }
    c.current_dir(cwd).env("PATH", crate::pr::search_path(&bin)).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0);
    Ok(c)
}

impl Chats {
    /// Chats that remember Claude's slash commands in `support_dir`.
    pub fn new(support_dir: &Path) -> Self {
        let commands = Commands { file: Some(support_dir.join("claude-commands.json")), seen: None };
        Chats { commands: Arc::new(Mutex::new(commands)), ..Default::default() }
    }

    /// The slash commands the agent accepts in a headless chat in `cwd`. Codex runs none outside its terminal.
    pub fn commands(&self, agent: &str, cwd: &str) -> Vec<String> {
        if agent != "claude" { return vec![] }
        self.commands.lock().unwrap_or_else(|e| e.into_inner()).lookup(cwd)
    }

    pub fn start(&self, tools: &Tools, agent: &str, cwd: &str, text: &str, images: Vec<Image>, settings: Settings) -> Result<u64, String> {
        if text.trim().is_empty() && images.is_empty() {
            return Err("Write a message first.".into());
        }
        settings.validate(agent)?;
        check_images(agent, &images)?;
        if !std::path::Path::new(cwd).is_dir() {
            return Err(format!("{cwd} is not a folder."));
        }
        let title = if text.trim().is_empty() { "Image".to_string() } else { truncate(text.trim().lines().next().unwrap_or_default(), 60) };
        let chat = self.make(agent, cwd, title, None);
        self.list.lock().unwrap_or_else(|e| e.into_inner()).insert(chat.id, chat.clone());
        Self::turn(tools, &chat, text, images, settings)?;
        Ok(chat.id)
    }

    fn make(&self, agent: &str, cwd: &str, title: String, external: Option<String>) -> Arc<Chat> {
        let id = {
            let mut n = self.next.lock().unwrap_or_else(|e| e.into_inner());
            *n += 1;
            *n
        };
        let chat = Arc::new(Chat {
            id,
            agent: agent.into(),
            cwd: cwd.into(),
            title,
            external,
            commands: self.commands.clone(),
            state: Mutex::new(State { transcript: Transcript::default(), plans: PlanBook::default(), planning_start: None, native_plan: None, previous_mode: None, status: Status::Idle, error: None, pid: None, stopping: false, handoff: None, handoff_error: None, handoff_token: 0, last: None, stdin: None, codex_turn: None, steering: None, steer_error: None, question: None, approval: None, executing_plan: false, retry: None, queued: VecDeque::new(), queue_paused: false, launching_queued: None, next_message_id: 0, history: None }),
        });
        chat
    }

    /// Register a hook-reported session's history without reading its file; the same session reopens the same view.
    /// Replies resume the session headless, one turn at a time, and the session stays the agent's own.
    pub fn open_history(&self, agent: &str, cwd: &str, session_id: &str, path: &str) -> Result<u64, String> {
        if !matches!(agent, "claude" | "codex") { return Err(format!("Unknown agent {agent}")) }
        if session_id.is_empty() || !path.ends_with(".jsonl") { return Err("This session has no history file.".into()) }
        // One lock over lookup and insert, so two quick taps still share one view.
        let mut list = self.list.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = list.values().find(|c| c.agent == agent && c.external.as_deref() == Some(session_id)) {
            return Ok(c.id);
        }
        let chat = self.make(agent, cwd, String::new(), Some(session_id.into()));
        {
            let mut g = chat.lock();
            g.transcript.session_id = Some(session_id.into());
            g.history = Some(History { path: path.into(), offset: 0 });
        }
        list.insert(chat.id, chat.clone());
        Ok(chat.id)
    }

    fn get(&self, id: u64) -> Result<Arc<Chat>, String> {
        self.list.lock().unwrap_or_else(|e| e.into_inner()).get(&id).cloned().ok_or_else(|| "That chat no longer exists.".into())
    }

    pub fn send(&self, tools: &Tools, id: u64, text: &str, images: Vec<Image>, settings: Settings) -> Result<(), String> {
        self.send_message(tools, id, text, images, settings, false)
    }

    /// Composer submissions queue if a turn is still active when they reach the core.
    pub fn submit(&self, tools: &Tools, id: u64, text: &str, images: Vec<Image>, settings: Settings) -> Result<(), String> {
        self.send_message(tools, id, text, images, settings, true)
    }

    fn send_message(&self, tools: &Tools, id: u64, text: &str, images: Vec<Image>, settings: Settings, allow_queue: bool) -> Result<(), String> {
        let chat = self.get(id)?;
        if text.trim().is_empty() && images.is_empty() {
            return Err("Write a message first.".into());
        }
        settings.validate(&chat.agent)?;
        check_images(&chat.agent, &images)?;
        let mut g = chat.lock();
        if allow_queue && g.status == Status::Running && g.handoff.is_none() {
            if g.queued.len() == QUEUED_MESSAGE_LIMIT { return Err("The message queue is full.".into()); }
            let bytes = g.queued.iter().map(|message| QueuedMessage::bytes(&message.text, &message.images)).sum::<usize>();
            if bytes + QueuedMessage::bytes(text, &images) > QUEUE_BYTES_LIMIT {
                return Err("Queued messages and images can total up to 4 MB.".into());
            }
            g.next_message_id += 1;
            let id = g.next_message_id;
            g.queued.push_back(QueuedMessage { id, text: text.into(), images, settings });
            return Ok(());
        }
        Self::turn_locked(tools, &chat, g, text, images, settings, None)
    }

    pub fn remove_queued(&self, id: u64, message_id: u64) -> Result<(), String> {
        let chat = self.get(id)?;
        let mut g = chat.lock();
        if g.sending_queued(message_id) {
            return Err("That message is being sent.".into());
        }
        g.take_queued(message_id).ok_or("That message is no longer queued.")?;
        g.steer_error = None;
        Ok(())
    }

    pub fn send_queued(&self, tools: &Tools, id: u64, message_id: u64) -> Result<(), String> {
        let chat = self.get(id)?;
        let mut g = chat.lock();
        if g.transcript.is_signed_out() { return Err("Sign in to send queued messages.".into()); }
        if g.handoff.is_some() { return Err("This chat is open in another app.".into()); }
        if g.sending_queued(message_id) { return Err("That message is already being sent.".into()); }
        let index = g.queued.iter().position(|message| message.id == message_id)
            .ok_or("That message is no longer queued.")?;
        if g.status == Status::Running {
            let stdin = g.stdin.clone().filter(|_| !g.stopping).ok_or("The active turn isn't ready for a follow-up.")?;
            if g.steering.is_some() { return Err("A follow-up is already being sent.".into()); }
            let message = &g.queued[index];
            let (acknowledgment, request, turn_id) = if chat.agent == "codex" {
                let (Some(thread_id), Some(turn_id)) = (g.transcript.session_id.as_deref(), g.codex_turn.as_deref()) else {
                    return Err("Codex hasn't started its turn yet.".into());
                };
                let request_id = message_id + codex::TURN;
                (json!(request_id), codex::steer(request_id, thread_id, turn_id, &message.text), Some(turn_id.into()))
            } else {
                // CLI replay messages echo this identifier when Claude takes the input.
                let acknowledgment = json!(message_uuid()?);
                let mut request = claude_message(&message.text, &message.images);
                request["uuid"] = acknowledgment.clone();
                (acknowledgment, request, None)
            };
            g.steering = Some(Steering { message_id, acknowledgment: acknowledgment.clone(), turn_id });
            g.steer_error = None;
            drop(g);
            // Piped images can exceed the pipe buffer. Keep the composer and Stop responsive.
            std::thread::spawn(move || {
                let result = codex::write(&mut *stdin.lock().unwrap_or_else(|e| e.into_inner()), &request);
                drop(stdin);
                if let Err(error) = result {
                    let mut g = chat.lock();
                    if g.steering.as_ref().is_some_and(|s| s.acknowledgment == acknowledgment) {
                        g.acknowledge_steer(&acknowledgment, Some(&error.to_string()));
                        if g.codex_turn.is_none() && chat.agent == "codex" { g.stdin = None; }
                    }
                }
            });
            return Ok(());
        }
        Self::launch_queued(tools, &chat, g, index)
    }

    fn launch_queued(tools: &Tools, chat: &Arc<Chat>, mut g: MutexGuard<'_, State>, index: usize) -> Result<(), String> {
        let message = &g.queued[index];
        let (text, images, settings) = (message.text.clone(), message.images.clone(), message.settings.clone());
        let claude_uuid = (chat.agent == "claude").then(message_uuid).transpose()?;
        g.launching_queued = Some(QueuedLaunch { message_id: message.id, caption: String::new(), claude_uuid });
        Self::turn_locked(tools, chat, g, &text, images, settings, None)
    }

    /// Answer the open AskUserQuestion (`answers` maps each question to its chosen label), or decline with None.
    pub fn answer(&self, id: u64, answers: Option<Value>) -> Result<(), String> {
        let chat = self.get(id)?;
        let mut g = chat.lock();
        let q = g.question.take().ok_or("No question is waiting.")?;
        let body = match answers {
            Some(a) => {
                let mut input = q.input;
                input["answers"] = a;
                json!({"behavior": "allow", "updatedInput": input})
            }
            None => json!({"behavior": "deny", "message": "The user chose not to answer."}),
        };
        reply(&mut g, &q.request_id, body);
        Ok(())
    }

    pub fn permission(&self, id: u64, request_id: &str, allow: bool) -> Result<(), String> {
        let chat = self.get(id)?;
        let mut g = chat.lock();
        if g.stopping || g.status != Status::Running || !g.approval.as_ref().is_some_and(|a| a.request_id == request_id) {
            return Err("That permission request is no longer active.".into());
        }
        let approval = g.approval.take().unwrap();
        let body = if allow { json!({"behavior":"allow", "updatedInput":approval.input}) }
            else { json!({"behavior":"deny", "message":"The user denied this tool request."}) };
        let line = json!({"type":"control_response", "response":{"subtype":"success", "request_id":request_id, "response":body}});
        let stdin = g.stdin.as_ref().ok_or("The agent is no longer accepting responses.")?;
        codex::write(&mut *stdin.lock().unwrap_or_else(|e| e.into_inner()), &line)
            .map_err(|e| format!("Could not deliver the permission response: {e}. Stop this turn before retrying."))
    }

    pub fn request_handoff(&self, id: u64, target: &str) -> Result<(), String> {
        let chat = self.get(id)?;
        if chat.external.is_some() { return Err("Jump to this session to continue it in its own app.".into()) }
        match target {
            "terminal" | "iterm" | "ghostty" => {},
            "claudeDesktop" if chat.agent == "claude" => {},
            "codexDesktop" if chat.agent == "codex" => {},
            _ => return Err("That destination is not supported for this agent.".into()),
        }
        let mut g = chat.lock();
        if !g.queued.is_empty() { return Err("Send or remove queued messages before opening this chat in another app.".into()); }
        // An opened chat can be continued in the same app again or in another one; only an attempt still
        // in flight blocks a new one. A failure or cancel puts back the destination it was open in.
        let previous = if let Some(h) = &g.handoff {
            if h.status != "opened" {
                return Err("A handoff is already active for this chat.".into());
            }
            Some(h.target.clone())
        } else { None };
        let reopened = previous.is_some();
        g.handoff_token = g.handoff_token.checked_add(1).ok_or("Too many handoff attempts for this chat.")?;
        g.handoff = Some(Handoff { token: g.handoff_token, target: target.into(), status: "queued", reopened, previous });
        g.handoff_error = None;
        Ok(())
    }

    pub fn cancel_handoff(&self, id: u64) -> Result<(), String> {
        let chat = self.get(id)?;
        let mut g = chat.lock();
        let h = g.handoff.as_ref().ok_or("No handoff is queued.")?;
        if h.status != "queued" { return Err("Only a queued handoff can be cancelled.".into()); }
        Self::restore_handoff(&mut g);
        Ok(())
    }

    // A failed or cancelled reopen must never make the original notch transcript writable.
    fn restore_handoff(g: &mut State) {
        if g.handoff.as_ref().is_some_and(|h| h.reopened) {
            let h = g.handoff.as_mut().unwrap();
            h.status = "opened";
            if let Some(previous) = h.previous.take() { h.target = previous; }
        } else {
            g.handoff = None;
        }
    }

    pub fn claim_handoffs(&self, tools: &Tools) -> Value {
        let list = self.list.lock().unwrap_or_else(|e| e.into_inner());
        let mut claims = Vec::new();
        for chat in list.values().filter(|chat| chat.external.is_none()) {
            let mut g = chat.lock();
            if g.status == Status::Running || !g.handoff.as_ref().is_some_and(|h| h.status == "queued") {
                continue;
            }
            let resolved = (|| {
                let session = g.transcript.session_id.as_deref().filter(|s| !s.trim().is_empty())
                    .ok_or_else(|| "The agent did not provide a native session to resume.".to_string())?;
                if !std::path::Path::new(&chat.cwd).is_dir() {
                    return Err(format!("{} is no longer a folder.", chat.cwd));
                }
                let bin = tools.find(&chat.agent).ok_or_else(|| format!("Could not find {} on this Mac.", chat.agent))?;
                let path = crate::pr::search_path(&bin);
                let bin = std::fs::canonicalize(bin).map_err(|e| format!("Could not resolve the agent executable: {e}"))?;
                use std::os::unix::fs::PermissionsExt;
                if std::fs::metadata(&bin).map_err(|e| e.to_string())?.permissions().mode() & 0o111 == 0 {
                    return Err(format!("{} is not executable.", bin.display()));
                }
                Ok(json!({"id": chat.id, "agent": chat.agent, "cwd": chat.cwd,
                    "sessionId": session, "target": g.handoff.as_ref().unwrap().target,
                    "args": g.last.clone().unwrap_or_default().args(&chat.agent),
                    "token": g.handoff.as_ref().unwrap().token,
                    "bin": bin, "path": path.to_string_lossy()}))
            })();
            match resolved {
                Ok(claim) => {
                    g.handoff.as_mut().unwrap().status = "launching";
                    claims.push(claim);
                }
                Err(error) => {
                    Self::restore_handoff(&mut g);
                    g.handoff_error = Some(error);
                }
            }
        }
        Value::Array(claims)
    }

    pub fn finish_handoff(&self, id: u64, token: u64, error: Option<&str>) -> Result<(), String> {
        let chat = self.get(id)?;
        let mut g = chat.lock();
        if !g.handoff.as_ref().is_some_and(|h| h.token == token && matches!(h.status, "launching" | "opened")) {
            return Err("That handoff attempt is no longer active.".into());
        }
        if error.is_none() && g.handoff.as_ref().is_some_and(|h| h.status == "opened") {
            return Ok(()); // duplicate success must not clear a later failure receipt
        }
        if let Some(error) = error {
            // Once opened, external turns may exist; a later exit cannot return ownership.
            if g.handoff.as_ref().is_some_and(|h| h.status == "launching") {
                Self::restore_handoff(&mut g);
            }
            g.handoff_error = Some(error.into());
        } else {
            g.handoff.as_mut().unwrap().status = "opened";
            g.handoff_error = None;
        }
        Ok(())
    }

    /// Kill the running turn's process group; the turn's reader thread settles the chat to idle.
    pub fn stop(&self, id: u64) {
        if let Ok(chat) = self.get(id) {
            let mut g = chat.lock();
            if g.status == Status::Running {
                g.stopping = true; // also covers a Stop that lands before the process is spawned
                g.approval = None;
                g.question = None;
                if let Some(pid) = g.pid {
                    unsafe { libc::kill(-pid, libc::SIGTERM) };
                }
            }
        }
    }

    /// Forget the chat: stop its turn if one is running, then drop it and its transcript.
    pub fn delete(&self, id: u64) {
        self.stop(id);
        self.list.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
    }

    /// Free an external history view without stopping a resumed turn.
    pub fn discard_history(&self, id: u64) {
        let mut list = self.list.lock().unwrap_or_else(|e| e.into_inner());
        let Some(chat) = list.get(&id).filter(|chat| chat.external.is_some()).cloned() else { return };
        let g = chat.lock();
        if g.status != Status::Running && g.queued.is_empty() {
            list.remove(&id);
        }
    }

    pub fn transcript(&self, id: u64, since: u64) -> Result<Value, String> {
        self.transcript_since(id, since, None)
    }

    /// As `transcript`; unchanged plans, approvals, questions and queue metadata are omitted.
    pub fn transcript_since(&self, id: u64, since: u64, meta: Option<&str>) -> Result<Value, String> {
        let chat = self.get(id)?;
        let mut g = chat.lock();
        tail(&mut g, &chat.agent);
        let entries = g.transcript.since(since);
        let held = json!({
            "plans": g.plans.documents(),
            "question": g.question.as_ref().map(|q| &q.input),
            "approval": g.approval.as_ref().map(|a| json!({"requestId":a.request_id,"tool":a.tool,"detail":serde_json::to_string_pretty(&a.input).unwrap_or_default()})),
            "queuedMessages": g.queued.iter().map(|m| m.summary(g.sending_queued(m.id))).collect::<Vec<_>>(),
            "queuePaused": g.queue_paused,
            "steerError": g.steer_error,
            "canSteer": g.status == Status::Running && !g.stopping && g.stdin.is_some() && g.steering.is_none()
                && (chat.agent == "claude" || g.codex_turn.is_some()),
        });
        let mut response = json!({
            "status": g.status.name(), "error": g.error, "sessionId": g.transcript.session_id,
            "handoff": g.handoff, "handoffError": g.handoff_error, "settings": g.last,
            "rev": g.transcript.rev,
        });
        // Chat summaries and handoffs also need this lock. Encode rows after releasing it.
        drop(g);
        let revision = revision_of(&held);
        if meta != Some(revision.as_str()) {
            for key in ["plans", "question", "approval", "queuedMessages", "queuePaused", "steerError", "canSteer"] { response[key] = held[key].clone() }
        }
        response["metaRevision"] = json!(revision);
        response["entries"] = Value::Array(entries.into_iter().map(|(index, entry)| {
            let mut value = serde_json::to_value(entry).unwrap_or(Value::Null);
            value["index"] = json!(index);
            value
        }).collect());
        Ok(response)
    }

    pub fn list(&self) -> Value {
        let mut chats: Vec<_> = self.list.lock().unwrap_or_else(|e| e.into_inner()).values().filter(|c| c.external.is_none()).cloned().collect();
        chats.sort_by_key(|c| c.id);
        Value::Array(chats.iter().map(|c| c.summary()).collect())
    }

    /// The chat list with its revision; nothing when the caller already holds that revision.
    pub fn list_since(&self, revision: Option<&str>) -> Value {
        let list = self.list();
        let current = revision_of(&list);
        if revision == Some(current.as_str()) { return Value::Null }
        json!({"revision": current, "chats": list})
    }

    pub fn kill_all(&self) {
        let ids: Vec<u64> = self.list.lock().unwrap_or_else(|e| e.into_inner()).keys().copied().collect();
        ids.into_iter().for_each(|id| self.stop(id));
    }

    pub fn plan_action(&self, tools: &Tools, id: u64, version: u64, action: &str, feedback: Option<&str>) -> Result<(), String> {
        let chat = self.get(id)?;
        if chat.agent != "claude" { return Err("Continue this plan in its source session.".into()); }
        Self::turn_inner(tools, &chat, "", vec![], Settings::default(), Some((version, action, feedback.unwrap_or_default())))
    }

    /// Run `claude auth login` (it opens the browser), then replay the turn that failed signed out.
    pub fn login(&self, tools: &Tools, id: u64) -> Result<(), String> {
        let chat = self.get(id)?;
        if chat.agent != "claude" { return Err("Sign in to Codex from Terminal with `codex login`.".into()); }
        let bin = tools.find("claude").ok_or("Could not find claude on this Mac.")?;
        let mut g = chat.lock();
        if g.status == Status::Running { return Err("The agent is still working.".into()); }
        if g.handoff.is_some() { return Err("Continue this chat in its handoff destination, or cancel the queued handoff.".into()); }
        if !g.transcript.is_signed_out() { return Err("This chat is already signed in.".into()); }
        // ponytail: output is dropped; the browser opening is the whole flow. Surface the printed URL if it ever fails to open.
        let child = Command::new(&bin).args(["auth", "login"]).current_dir(&chat.cwd).env("PATH", crate::pr::search_path(&bin))
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn().map_err(|e| e.to_string())?;
        g.transcript.notice("Finish signing in in your browser.");
        g.status = Status::Running;
        g.stopping = false;
        g.error = None;
        g.pid = Some(child.id() as i32);
        drop(g);
        let (tools, chat) = (tools.clone(), chat.clone());
        std::thread::spawn(move || {
            let mut child = child;
            let ok = child.wait().is_ok_and(|s| s.success());
            let mut g = chat.lock();
            g.pid = None;
            g.status = Status::Idle;
            if g.stopping || !ok { g.transcript.signed_out("Sign-in didn't finish. Try again."); return }
            let Some(r) = g.retry.take() else { g.transcript.notice("Signed in."); return };
            drop(g);
            let decision = r.decision.as_ref().map(|(v, a, f)| (*v, a.as_str(), f.as_str()));
            if let Err(e) = Self::turn_inner(&tools, &chat, &r.text, r.images, r.settings, decision) { chat.lock().transcript.error(&e) }
        });
        Ok(())
    }

    fn turn(tools: &Tools, chat: &Arc<Chat>, text: &str, images: Vec<Image>, settings: Settings) -> Result<(), String> {
        Self::turn_inner(tools, chat, text, images, settings, None)
    }

    fn turn_inner(tools: &Tools, chat: &Arc<Chat>, text: &str, images: Vec<Image>, settings: Settings, decision: Option<(u64, &str, &str)>) -> Result<(), String> {
        Self::turn_locked(tools, chat, chat.lock(), text, images, settings, decision)
    }

    fn turn_locked(tools: &Tools, chat: &Arc<Chat>, mut g: MutexGuard<'_, State>, text: &str, images: Vec<Image>, mut settings: Settings, decision: Option<(u64, &str, &str)>) -> Result<(), String> {
        let retry = Retry { text: text.into(), images: images.clone(), settings: settings.clone(), decision: decision.map(|(v, a, f)| (v, a.into(), f.into())) };
        let mut text = text.to_string();
        let (session, queued_uuid) = {
            if g.handoff.is_some() {
                return Err("Continue this chat in its handoff destination, or cancel the queued handoff.".into());
            }
            if g.status == Status::Running {
                return Err("The agent is still working.".into());
            }
            tail(&mut g, &chat.agent);
            if let Some((version, action, feedback)) = decision {
                g.plans.decide(version, action, feedback)?;
                if action == "reject" { return Ok(()); }
                let markdown = g.plans.documents().iter().find(|p| p.version == version).unwrap().markdown.clone();
                settings = g.last.clone().unwrap_or_default();
                if action == "implement" {
                    settings.mode = g.previous_mode.clone();
                    text = format!("Implement plan version {version} exactly as reviewed:\n\n{markdown}");
                } else {
                    settings.mode = Some("plan".into());
                    text = format!("Revise plan version {version}. Stay in planning mode; do not implement.\n\nReviewed plan:\n{markdown}\n\nFeedback:\n{feedback}");
                }
            }
            if decision.is_none() && g.launching_queued.is_none() { g.plans.supersede_ready(); }
            if settings.mode.as_deref() == Some("plan") && g.last.as_ref().is_some_and(|s| s.mode.as_deref() != Some("plan")) {
                g.previous_mode = g.last.as_ref().and_then(|s| s.mode.clone());
            }
            g.transcript.turn += 1;
            // A change back to all-Default still shows, so the user sees that a choice was turned off.
            let caption = match (&g.last, settings.caption()) {
                (Some(prev), _) if prev == &settings => String::new(),
                (Some(_), c) if c.is_empty() => "Default".to_string(),
                (_, c) => c,
            };
            let queued_uuid = if let Some(launch) = g.launching_queued.as_mut() {
                launch.caption = caption;
                launch.claude_uuid.clone()
            } else {
                g.transcript.user(if decision.is_some_and(|(_, a, _)| a == "implement") { "Implement the plan." } else { &text }, caption, images.len());
                None
            };
            g.planning_start = None;
            g.native_plan = None;
            if chat.agent == "claude" && settings.mode.as_deref() == Some("plan") {
                g.plans.begin();
                g.planning_start = Some(g.transcript.entries.len());
            }
            g.last = Some(settings.clone());
            g.executing_plan = decision.is_some_and(|(_, action, _)| action == "implement");
            g.retry = Some(retry);
            g.error = None;
            g.steer_error = None;
            g.stopping = false;
            g.status = Status::Running;
            (g.transcript.session_id.clone(), queued_uuid)
        };
        drop(g);
        let spawned = command(tools, &chat.agent, &chat.cwd, session.as_deref(), &settings).and_then(|mut c| {
            // Resuming Claude otherwise restores the session's saved Plan mode even with no flag.
            if decision.is_some_and(|(_, a, _)| a == "implement") && settings.mode.is_none() {
                c.args(["--permission-mode", "default"]);
            }
            c.spawn().map_err(|e| e.to_string())
        });
        let mut child = match spawned {
            Ok(c) => c,
            Err(e) => {
                let mut g = chat.lock();
                if g.launching_queued.take().is_some() {
                    g.steer_error = Some(format!("Could not send queued message: {e}"));
                    g.queue_paused = true;
                    g.status = Status::Idle;
                    g.planning_start = None;
                    g.plans.finish(None);
                    return Ok(());
                }
                g.transcript.error(&e);
                g.error = Some(e.clone());
                g.status = Status::Failed;
                g.planning_start = None;
                g.plans.finish(None);
                if let Some((version, _, _)) = decision { g.plans.launch_failed(version, &e); return Err(e); }
                return Ok(());
            },
        };
        {
            let mut g = chat.lock();
            g.pid = Some(child.id() as i32);
            if g.stopping {
                unsafe { libc::kill(-(child.id() as i32), libc::SIGTERM) };
            }
        }
        let (out, mut err) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
        let mut stdin = child.stdin.take();
        let (chat, tools) = (chat.clone(), tools.clone());
        std::thread::spawn(move || {
            let stderr = std::thread::spawn(move || {
                let mut s = String::new();
                let _ = err.by_ref().take(64_000).read_to_string(&mut s);
                let _ = std::io::copy(&mut err, &mut std::io::sink()); // keep draining so a chatty agent never blocks on a full pipe
                s
            });
            let mut protocol_error = None;
            if let Some(w) = stdin.as_mut() {
                let mut first = if chat.agent == "codex" { codex::initialize() } else { claude_message(&text, &images) };
                if let Some(uuid) = &queued_uuid { first["uuid"] = json!(uuid); }
                if let Err(error) = codex::write(w, &first) {
                    protocol_error = Some(error.to_string());
                    stdin = None;
                }
            }
            chat.lock().stdin = stdin.map(|writer| Arc::new(Mutex::new(writer)));
            let mut finished = false;
            let mut turn_success = false;
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                let Ok(mut v) = serde_json::from_str::<Value>(&line) else { continue };
                if let Some(names) = v["slash_commands"].as_array().filter(|_| v["subtype"] == "init") {
                    let names = names.iter().filter_map(|n| n.as_str().map(str::to_string)).collect();
                    chat.commands.lock().unwrap_or_else(|e| e.into_inner()).record(&chat.cwd, names);
                }
                let mut g = chat.lock();
                if chat.agent == "codex" {
                    match codex_message(&mut g, &v, session.as_deref(), &text, &settings, finished) {
                        Ok(Some(event)) => v = event,
                        Ok(None) => {
                            if finished && g.steering.is_none() { g.stdin = None; }
                            continue;
                        }
                        Err(error) => {
                            protocol_error = Some(error);
                            g.stdin = None;
                            break;
                        }
                    }
                } else if v["type"] == "user" && v["isReplay"] == true {
                    if queued_uuid.as_deref().is_some_and(|uuid| v["uuid"] == uuid) {
                        g.accept_queued_launch();
                    } else {
                        g.acknowledge_steer(&v["uuid"], None);
                    }
                    continue;
                }
                if matches!(v["type"].as_str(), Some("control_request" | "control_cancel_request")) {
                    control(&mut g, &v);
                    continue;
                }
                if v["type"] == "assistant" {
                    for b in v["message"]["content"].as_array().into_iter().flatten() {
                        if b["name"] == "ExitPlanMode" { if let Some(p) = b["input"]["plan"].as_str() { g.native_plan = Some(p.into()); } }
                    }
                }
                match v["type"].as_str() {
                    Some("result") => turn_success = v["is_error"] == false && v["subtype"].as_str().is_none_or(|s| s == "success"),
                    Some("turn.completed") => turn_success = true,
                    _ => {}
                }
                if chat.agent == "claude" {
                    // Claude can take a message after the final model call. Keep reading until the
                    // forwarded input is acknowledged and has produced its own result.
                    finished |= g.transcript.apply_claude(&v) && (g.steering.is_none() || !turn_success);
                } else if g.transcript.apply_codex(&v) {
                    g.codex_turn = None;
                    finished = true;
                }
                if let Some(start) = g.planning_start {
                    let markdown = g.native_plan.clone().unwrap_or_else(|| g.transcript.entries[start..].iter().filter(|e| e.kind == "assistant").map(|e| e.text.as_str()).collect::<Vec<_>>().join("\n\n"));
                    g.plans.update(&markdown);
                }
                if finished && (chat.agent == "claude" || g.steering.is_none()) { g.stdin = None; }
            }
            let code = child.wait().ok().and_then(|s| s.code());
            let stderr = stderr.join().unwrap_or_default();
            let mut g = chat.lock();
            if let Some(h) = g.history.as_mut() { h.offset = std::fs::metadata(&h.path).map_or(h.offset, |m| m.len()) }
            g.pid = None;
            g.stdin = None;
            g.codex_turn = None;
            if g.steering.take().is_some() && !g.stopping {
                g.steer_error = Some("The agent ended before acknowledging the follow-up.".into());
            }
            if g.launching_queued.take().is_some() && !g.stopping {
                g.steer_error = Some("The agent ended before accepting the queued message.".into());
            }
            g.question = None;
            g.approval = None;
            g.executing_plan = false;
            if g.planning_start.take().is_some() {
                // Like Claude Code, the plan appears once, after the turn; a failed turn's output is never a plan.
                let success = turn_success && finished && code == Some(0) && !g.stopping && g.plans.has_draft();
                let anchor = success.then(|| g.transcript.push(Entry::new("plan", "")));
                g.plans.finish(anchor);
            }
            // Signing in replays the decision, so the plan it acted on must be decidable again.
            if g.transcript.is_signed_out() {
                if let Some(v) = g.retry.as_ref().and_then(|r| r.decision.as_ref()).filter(|d| d.1 == "implement").map(|d| d.0) { g.plans.launch_failed(v, SIGNED_OUT) }
            }
            if g.stopping {
                g.transcript.notice("Stopped");
                g.status = Status::Idle;
            } else if let Some(error) = protocol_error.filter(|_| !finished) {
                g.transcript.error(&error);
                g.error = Some(error);
                g.status = Status::Failed;
            } else if !finished && (chat.agent == "codex" || code != Some(0)) {
                let why = stderr.trim();
                let msg = if why.is_empty() { format!("The agent exited unexpectedly (code {}).", code.map_or("none".into(), |c| c.to_string())) } else { truncate(why, STDERR_LIMIT) };
                g.transcript.error(&msg);
                g.error = Some(msg);
                g.status = Status::Failed;
            } else {
                g.status = Status::Idle;
            }
            let completed = turn_success && finished && code == Some(0) && !g.stopping && g.steer_error.is_none();
            if !completed && !g.queued.is_empty() { g.queue_paused = true; }
            if completed && !g.queue_paused && g.handoff.is_none() && !g.queued.is_empty() {
                let _ = Self::launch_queued(&tools, &chat, g, 0);
            }
        });
        Ok(())
    }

}

#[cfg(test)]
mod delegation_tests {
    use super::*;

    fn claude(t: &mut Transcript, v: Value) { t.apply_claude_file(&v); }

    fn task(t: &Transcript, i: usize) -> &Delegation { t.entries[i].task.as_ref().unwrap() }

    fn spawn(id: &str, extra: Value) -> Value {
        let mut input = json!({"description": "Read the skill repo", "subagent_type": "web-fetch", "prompt": "Fetch it.\nSummarise."});
        input.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        json!({"type": "assistant", "uuid": "a", "message": {"content": [{"type": "tool_use", "id": id, "name": "Agent", "input": input}]}})
    }

    fn result(id: &str, text: &str, err: bool) -> Value {
        json!({"type": "user", "uuid": "u", "message": {"content": [{"type": "tool_result", "tool_use_id": id, "content": text, "is_error": err}]}})
    }

    #[test]
    fn claude_agent_is_running_until_its_report_returns() {
        let mut t = Transcript::default();
        claude(&mut t, spawn("t1", json!({})));
        assert_eq!((task(&t, 0).state, task(&t, 0).title.as_str(), task(&t, 0).agent.as_str()), ("running", "Read the skill repo", "web-fetch"));
        claude(&mut t, result("t1", "Found three steps.", false));
        assert_eq!((task(&t, 0).state, task(&t, 0).result.as_str()), ("completed", "Found three steps."));
        assert_eq!(t.entries[0].status, "done");
    }

    #[test]
    fn claude_background_launch_is_not_completion_until_notified() {
        let mut t = Transcript::default();
        claude(&mut t, spawn("t1", json!({"run_in_background": true})));
        claude(&mut t, result("t1", "Async agent launched successfully.", false));
        assert_eq!(task(&t, 0).state, "launched");
        let note = "<task-notification>\n<task-id>x</task-id>\n<tool-use-id>t1</tool-use-id>\n<status>completed</status>\n<summary>Agent \"Read\" completed</summary>\n</task-notification>";
        claude(&mut t, json!({"type": "user", "uuid": "n", "message": {"content": note}}));
        assert_eq!((task(&t, 0).state, task(&t, 0).result.as_str()), ("completed", "Agent \"Read\" completed"));
        assert_eq!(t.entries.len(), 1, "a notification is not a user message");
    }

    #[test]
    fn claude_agent_failure_and_other_tools_stay_plain() {
        let mut t = Transcript::default();
        claude(&mut t, spawn("t1", json!({})));
        claude(&mut t, result("t1", "boom", true));
        assert_eq!((task(&t, 0).state, t.entries[0].status), ("failed", "error"));
        claude(&mut t, json!({"type": "assistant", "uuid": "b", "message": {"content": [{"type": "tool_use", "id": "t2", "name": "Bash", "input": {"command": "ls"}}]}}));
        assert!(t.entries[1].task.is_none());
    }

    fn activity(kind: &str) -> Value {
        json!({"type": "event_msg", "payload": {"type": "item_completed", "item": {"type": "SubAgentActivity", "id": "x", "kind": kind, "agent_thread_id": "th1", "agent_path": "/root/standards_review"}}})
    }

    #[test]
    fn codex_subagent_start_and_completion_share_one_row() {
        let mut t = Transcript::default();
        t.apply_codex_file(&activity("started"));
        assert_eq!((task(&t, 0).state, task(&t, 0).title.as_str(), t.entries[0].status), ("running", "Standards review", "running"));
        t.apply_codex_file(&activity("interacted"));
        t.apply_codex_file(&activity("completed"));
        t.apply_codex_file(&activity("started"));
        assert_eq!(t.entries.len(), 1);
        assert_eq!((task(&t, 0).state, t.entries[0].status), ("completed", "done"));
    }

    #[test]
    fn codex_live_spawn_reports_the_delegates_own_status() {
        let mut t = Transcript::default();
        let item = |status: &str, agent: &str| json!({"type": "item.completed", "item": {"id": "c1", "type": "collab_tool_call", "tool": "spawn_agent", "status": status,
            "prompt": "Review the diff", "receiver_thread_ids": ["th9"], "agents_states": {"th9": {"status": agent, "message": "ok"}}}});
        t.apply_codex(&item("completed", "running"));
        assert_eq!((task(&t, 0).state, task(&t, 0).title.as_str()), ("running", "Review the diff"));
        t.apply_codex(&item("completed", "completed"));
        assert_eq!((task(&t, 0).state, task(&t, 0).result.as_str()), ("completed", "ok"));
    }
}

#[cfg(test)]
mod delegation_followup_tests {
    use super::*;

    #[test]
    fn live_claude_notification_completes_a_background_agent() {
        let mut t = Transcript::default();
        t.apply_claude(&json!({"type": "assistant", "message": {"id": "m", "content": [{"type": "tool_use", "id": "t1", "name": "Agent", "input": {"description": "Dig", "run_in_background": true}}]}}));
        t.apply_claude(&json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "t1", "content": "Async agent launched"}]}}));
        assert_eq!(t.entries[0].task.as_ref().unwrap().state, "launched");
        t.apply_claude(&json!({"type": "system", "subtype": "task_notification", "tool_use_id": "t1", "status": "completed", "summary": "done"}));
        assert_eq!(t.entries[0].task.as_ref().unwrap().state, "completed");
        t.task_notification("<tool-use-id>t1</tool-use-id><status>stopped</status>");
        assert_eq!(t.entries[0].task.as_ref().unwrap().state, "interrupted");
    }

    #[test]
    fn shell_rows_keep_the_whole_command_and_codex_accepts_camel_case_items() {
        let mut t = Transcript::default();
        let long = "echo ".to_string() + &"x".repeat(300);
        t.tool("b1", "Bash", &json!({"command": long}));
        assert!(t.entries[0].input.chars().count() <= 201 && t.entries[0].command == long);
        t.apply_codex(&json!({"type": "item.completed", "item": {"id": "c", "type": "collabAgentToolCall", "tool": "spawnAgent", "status": "completed",
            "prompt": "Review", "receiverThreadIds": ["th"], "agentsStates": {"th": {"status": "completed", "message": "ok"}}}}));
        assert_eq!(t.entries[1].task.as_ref().unwrap().state, "completed");
    }
}
