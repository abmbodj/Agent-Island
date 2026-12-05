//! Session store and state machine: the single source of truth for every session's state.
use crate::diff::{self, DiffPreview};
use crate::protocol::HookMessage;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub type Millis = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Working,
    Idle,
    NeedsInput,
    Finished,
    Ended,
    Error,
    Stale,
}

/// Something the user must answer: a permission or a question.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Attention {
    pub id: u64,
    pub tool: String,
    /// Raw tool input (can be a whole file for Write); kept for the reply, never sent to the UI.
    #[serde(skip)]
    pub input: Value,
    pub since: Millis,
    /// "approval" | "question"
    pub kind: String,
    /// "Run command", "Edit auth.ts", "Question"
    pub title: String,
    /// The command, path or URL being approved.
    pub detail: String,
    pub diff: Option<DiffPreview>,
    pub questions: Vec<Question>,
    pub can_allow_session: bool,
    /// The agent is waiting on our answer (otherwise the card can only hand off to the session).
    pub held: bool,
    /// Which subagent asked, if not the main agent.
    pub subagent: Option<String>,
    /// The agent's own explanation ("May I create … with escalated write access?").
    pub note: Option<String>,
    /// Held only while the user is away: release it to let the agent show its own prompt.
    pub releasable: bool,
    /// Where the answer goes.
    #[serde(skip)]
    pub channel: Channel,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Channel {
    /// A blocked hook process (Claude).
    #[default]
    Hook,
    /// A JSON-RPC server request on a Codex app-server connection.
    AppServer { conn: u64, request_id: Value },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    /// Codex answers are keyed by id; Claude's by question text (id empty).
    pub id: String,
    pub question: String,
    pub header: String,
    pub options: Vec<QuestionOption>,
    pub multi_select: bool,
    /// A free-text answer is accepted.
    pub allows_other: bool,
    pub secret: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionOption {
    pub label: String,
    pub description: String,
}

/// The user's response to an attention item.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Allow,
    Deny,
    AllowSession,
    /// question text → chosen label(s) or free text
    Answers(BTreeMap<String, String>),
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub agent: String,
    pub cwd: String,
    pub project: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_root: Option<String>,
    pub state: State,
    pub activity: String,
    /// When the current state began (turn start while Working).
    pub since: Millis,
    pub pending: Vec<Attention>,
    /// Authoritative Codex proposals, distinct from its execution checklist.
    pub plans: Vec<ObservedPlan>,
    pub subagents: Vec<Subagent>,
    /// The agent process, watched for exit.
    pub pid: Option<i32>,
    pub terminal: Terminal,
    pub last_event: Millis,
    /// Answers go through the agent's app-server (Codex daemon) rather than a hook.
    pub inline: bool,
    #[serde(skip)]
    pub conn: Option<u64>,
    /// Terminal identity/PID came from the agent's own process; hook env must not overwrite it.
    #[serde(skip)]
    pub identity_locked: bool,
    /// Codex file changes seen in `item/started`, by item id, for approval diffs.
    #[serde(skip)]
    pub file_changes: BTreeMap<String, (String, DiffPreview)>,
    /// The Claude desktop app's next-step question, shown once the turn ends.
    #[serde(skip)]
    pub next_step: Option<Attention>,
    /// The desktop app offered to create a PR at the end of the turn: its recap, for the PR text.
    pub pr_offer: Option<String>,
    /// The agent's own transcript file, from its hooks, for the history view.
    pub transcript_path: Option<String>,
    /// A custom CODEX_HOME reported by the hook, for reading the thread's name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codex_home: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObservedPlan {
    pub version: u64,
    pub markdown: String,
    pub status: &'static str,
    #[serde(skip)]
    item_id: String,
    #[serde(skip)]
    turn_id: String,
    #[serde(skip)]
    completed: bool,
    #[serde(skip)]
    attention_id: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Subagent {
    pub id: String,
    pub kind: String,
    pub activity: String,
    pub done: bool,
    pub since: Millis,
}

/// Everything needed to find the session's terminal tab/pane later.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Terminal {
    pub program: Option<String>,
    pub bundle_id: Option<String>,
    pub tty: Option<String>,
    pub tmux: Option<String>,
    pub tmux_pane: Option<String>,
    pub iterm_session: Option<String>,
    pub term_session: Option<String>,
    /// The Claude desktop app's own id for the session (`local_…`), for its deep link.
    pub host_session: Option<String>,
    /// Hook's ancestors, nearest first.
    pub pids: Vec<i32>,
}

impl Terminal {
    fn from(msg: &HookMessage) -> Self {
        let e = |k: &str| msg.env.get(k).filter(|v| !v.is_empty()).cloned();
        Terminal {
            program: e("TERM_PROGRAM"),
            bundle_id: e("__CFBundleIdentifier"),
            tty: msg.tty.clone(),
            tmux: e("TMUX"),
            tmux_pane: e("TMUX_PANE"),
            iterm_session: e("ITERM_SESSION_ID"),
            term_session: e("TERM_SESSION_ID"),
            host_session: e("CLAUDE_CODE_HOST_SESSION_ID"),
            pids: msg.pids.iter().map(|p| p.pid).collect(),
        }
    }
}

/// The desktop app's display title and original project path, which can differ from a worktree's cwd.
fn desktop_project(dir: &Path, local_id: &str) -> Option<(Option<String>, Option<String>)> {
    // The id comes from a hook's environment and becomes a file name: only the app's own shape.
    let id = local_id.strip_prefix("local_")?;
    if id.is_empty() || id.len() > 64 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    for account in std::fs::read_dir(dir).ok()?.flatten() {
        for org in std::fs::read_dir(account.path()).into_iter().flatten().flatten() {
            let Ok(text) = std::fs::read_to_string(org.path().join(format!("{local_id}.json"))) else { continue };
            let v: Value = serde_json::from_str(&text).ok()?;
            let title = v["title"].as_str().filter(|t| !t.trim().is_empty());
            let cwd = v["originCwd"].as_str();
            let repo = cwd.and_then(|c| c.rsplit(std::path::is_separator).find(|s| !s.is_empty()));
            let root = cwd.filter(|c| std::path::Path::new(c).is_absolute());
            return Some((title.or(repo).map(str::to_string), root.map(str::to_string)));
        }
    }
    None
}

/// Claude desktop tools that wait for the user in the app's own UI rather than asking permission.
fn desktop_prompt(tool: &str, input: &Value) -> Option<&'static str> {
    match tool {
        "mcp__ccd_session__start_session" if input["initiation"] == "offer" => Some("Start this in its own session?"),
        "mcp__ccd_settings__set_setting" => Some("Approve a settings change"),
        "mcp__ccd_session_mgmt__set_session_permission_mode" => Some("Approve a permission-mode change"),
        "mcp__computer-use__request_access" => Some("Grant app access"),
        _ => None,
    }
}

/// Nothing tells us when this session goes away (no process or app-server connection to watch),
/// so it goes stale after a quiet spell. A waiting question never does.
fn unwatched(s: &Session) -> bool {
    matches!(s.state, State::Working | State::Idle | State::Finished) && s.pid.is_none() && s.conn.is_none()
}

/// The Claude desktop app's end-of-turn "next step" box.
const NEXT_STEP_TOOL: &str = "mcp__ccd_turn__wrap_up";

pub const ENDED_GRACE: Millis = 10_000;
pub const STALE_AFTER: Millis = 30 * 60_000;
pub const STALE_DROP: Millis = 2 * 60 * 60_000;
pub const SUBAGENT_FADE: Millis = 1_500;

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub sessions: Vec<Session>,
    /// Total items waiting for the user, across sessions.
    pub attention: usize,
    pub usage: Usage,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub claude: Option<AgentUsage>,
    pub codex: Option<AgentUsage>,
}

/// Rate-limit windows exactly as last reported by the agent. Never extrapolated.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUsage {
    pub observed_at: Millis,
    pub windows: Vec<LimitWindow>,
    /// Usage credits spent past the plan's limits this month. Only while credits are on and some are spent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credits: Option<Credits>,
}

/// Amounts in the currency's minor units (cents for USD), as Claude's usage endpoint reports them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Credits {
    /// When a live read last reported them. The status line carries them forward but can't refresh them.
    #[serde(default)]
    pub observed_at: Millis,
    pub used: f64,
    /// The monthly cap, when one is set.
    pub limit: Option<f64>,
    pub currency: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitWindow {
    pub label: String,
    pub used_percent: f64,
    pub resets_at: Millis,
}

/// The same usage numbers are saved again after this long, so their age survives a restart.
const USAGE_RESAVE: Millis = 5 * 60 * 1000;

#[derive(Default)]
pub struct Store {
    sessions: Vec<Session>,
    usage: Usage,
    /// The usage last handed out to be written to disk.
    usage_saved: Usage,
    next_id: u64,
    /// Replies owed to waiting hooks: (attention id, exact stdout). Drained by the server.
    replies: Vec<(u64, String)>,
    /// JSON-RPC responses owed to app-server connections: (connection, message).
    appserver_replies: Vec<(u64, Value)>,
    /// The Claude desktop app's session metadata (`<account>/<org>/local_<id>.json`); None = don't look.
    pub desktop_sessions: Option<PathBuf>,
    /// The identity-level view of the sessions last handed out to be written to disk.
    sessions_saved: String,
    /// When that was last written; a quiet spell still refreshes it so saved process ids stay trusted.
    sessions_saved_at: Millis,
}

/// What survives a restart of the island: enough to list the session and jump to it again.
/// Open approvals and questions don't (their hooks have already failed open), and neither do
/// plans or subagents, which the next hook event reports again.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedSession {
    id: String,
    agent: String,
    cwd: String,
    project: String,
    #[serde(default)]
    project_root: Option<String>,
    state: State,
    #[serde(default)]
    activity: String,
    since: Millis,
    #[serde(default)]
    pid: Option<i32>,
    #[serde(default)]
    terminal: Terminal,
    last_event: Millis,
    #[serde(default)]
    transcript_path: Option<String>,
    #[serde(default)]
    codex_home: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedSessions {
    saved_at: Millis,
    sessions: Vec<SavedSession>,
}

/// A saved process id is only trusted for this long; after that the number may belong to something else.
/// How long unchanged sessions go before the file is written again, to refresh its `saved_at`.
const SAVED_REFRESH: Millis = 60 * 60_000;
const SAVED_PID_TRUST: Millis = 12 * 60 * 60_000;

/// Withdraw every pending item, releasing waiting hooks with an empty (no-decision) reply.
fn clear_pending(s: &mut Session, replies: &mut Vec<(u64, String)>) {
    for a in s.pending.drain(..) {
        if a.held {
            replies.push((a.id, String::new()));
        }
    }
}

impl Session {
    fn set(&mut self, state: State, now: Millis) {
        if self.state != state {
            self.state = state;
            self.since = now;
        }
    }

    fn dismiss_next_step(&mut self, now: Millis) {
        // The next-step box lives in the app, which owns it again once the user goes there.
        self.pending.retain(|a| a.tool != NEXT_STEP_TOOL);
        if self.pending.is_empty() && self.state == State::NeedsInput {
            self.set(State::Idle, now);
        }
    }
}

impl Store {
    /// Apply one hook event. Returns an attention id when the hook must wait for the user's answer.
    pub fn handle(&mut self, msg: &HookMessage, now: Millis) -> Option<u64> {
        let Ok(p) = serde_json::from_str::<Value>(&msg.payload) else { return None };
        if msg.agent == "statusline" {
            let windows: Vec<LimitWindow> = [("five_hour", "5h"), ("seven_day", "7d")]
                .iter()
                .filter_map(|(key, label)| {
                    let w = &p["rate_limits"][key];
                    Some(LimitWindow {
                        label: label.to_string(),
                        used_percent: w["used_percentage"].as_f64()?,
                        resets_at: w["resets_at"].as_u64()? * 1000,
                    })
                })
                .filter(|w| w.resets_at > now)
                .collect();
            if !windows.is_empty() {
                // The status line doesn't report credits; the last live read's stand.
                let credits = self.usage.claude.as_ref().and_then(|u| u.credits.clone());
                self.usage.claude = Some(AgentUsage { observed_at: now, windows, credits });
            }
            return None;
        }
        let Some(id) = p["session_id"].as_str() else { return None };
        // Cursor's agent runs the Claude hooks in ~/.claude too; it isn't a session we track.
        // Nor is a one-shot `codex exec --ephemeral` (its hooks report a null transcript).
        if p.get("cursor_version").is_some() || (msg.agent == "codex" && p.get("transcript_path").is_some_and(Value::is_null)) {
            return None;
        }
        let idx = match self.sessions.iter().position(|s| s.id == id && s.agent == msg.agent) {
            Some(i) => i,
            None => {
                let cwd = p["cwd"].as_str().unwrap_or_default().to_string();
                let project = cwd.rsplit(std::path::is_separator).find(|s| !s.is_empty()).unwrap_or("").to_string();
                self.sessions.push(Session {
                    id: id.to_string(),
                    agent: msg.agent.clone(),
                    cwd,
                    project,
                    project_root: None,
                    state: State::Idle,
                    activity: String::new(),
                    since: now,
                    pending: vec![],
                    plans: vec![],
                    subagents: vec![],
                    pid: None,
                    terminal: Terminal::default(),
                    last_event: now,
                    inline: false,
                    conn: None,
                    identity_locked: false,
                    file_changes: BTreeMap::new(),
                    next_step: None,
                    pr_offer: None,
                    transcript_path: None,
                    codex_home: None,
                });
                self.sessions.len() - 1
            }
        };
        self.next_id += 1;
        let attention_id = self.next_id;
        let replies = &mut self.replies;
        let desktop_sessions = self.desktop_sessions.as_deref();
        let s = &mut self.sessions[idx];
        let tool = p["tool_name"].as_str().unwrap_or_default();
        let agent_id = p["agent_id"].as_str();
        s.last_event = now;
        if let Some(t) = p["transcript_path"].as_str().filter(|t| !t.is_empty()) { s.transcript_path = Some(t.into()) }
        if msg.agent == "codex" {
            s.codex_home = msg.env.get("CODEX_HOME").filter(|home| !home.is_empty()).cloned();
        }
        let event = p["hook_event_name"].as_str().unwrap_or_default();
        if !s.identity_locked {
            let host = s.terminal.host_session.take();
            s.terminal = Terminal::from(msg);
            if let Some(pid) = msg.env.get("CLAUDE_PID").and_then(|v| v.parse().ok()) {
                s.pid = Some(pid);
            }
            // The app titles a session after its first turn, so look again when a turn ends.
            if s.terminal.host_session != host || matches!(event, "SessionStart" | "Stop") {
                if let Some((name, root)) = desktop_sessions.zip(s.terminal.host_session.as_deref()).and_then(|(d, id)| desktop_project(d, id)) {
                    if let Some(name) = name { s.project = name; }
                    if root.is_some() { s.project_root = root; }
                }
            }
        }

        match event {
            "SessionStart" => {
                if matches!(s.state, State::Ended | State::Error | State::Stale) {
                    s.set(State::Idle, now);
                }
            }
            "SessionEnd" => {
                clear_pending(s, replies);
                for plan in &mut s.plans {
                    if matches!(plan.status, "writing" | "ready") { plan.status = "unavailable"; }
                }
                s.set(State::Ended, now);
            }
            "SubagentStart" => {
                if let Some(aid) = agent_id {
                    let kind = p["agent_type"].as_str().unwrap_or_default().to_string();
                    s.subagents.push(Subagent { id: aid.into(), kind, activity: "Starting".into(), done: false, since: now });
                }
            }
            "SubagentStop" => {
                if let Some(sub) = s.subagents.iter_mut().find(|a| Some(a.id.as_str()) == agent_id) {
                    sub.done = true;
                    sub.since = now;
                }
            }
            "UserPromptSubmit" => {
                clear_pending(s, replies);
                for plan in &mut s.plans {
                    match plan.status {
                        "ready" => plan.status = "superseded",
                        "writing" => plan.status = "unavailable",
                        _ => {}
                    }
                }
                s.next_step = None;
                s.pr_offer = None;
                s.state = State::Working;
                s.since = now;
                s.activity = "Thinking".into();
            }
            "PreToolUse" => {
                if s.state != State::NeedsInput {
                    s.set(State::Working, now);
                }
                let label = activity_label(tool, &p["tool_input"]);
                match agent_id {
                    None => s.activity = label,
                    Some(aid) => {
                        if let Some(sub) = s.subagents.iter_mut().find(|a| a.id == aid) {
                            sub.activity = label;
                        }
                    }
                }
                // Waits for you in the desktop app's own UI: hand off until the tool completes.
                if let (None, Some(title)) = (agent_id, desktop_prompt(tool, &p["tool_input"])) {
                    s.pending.push(Attention {
                        title: title.into(),
                        detail: p["tool_input"]["title"].as_str().unwrap_or_default().into(),
                        held: false,
                        can_allow_session: false,
                        ..attention(attention_id, tool, &p["tool_input"], now, None)
                    });
                    s.set(State::NeedsInput, now);
                }
            }
            "PermissionRequest" if s.agent == "codex" => {
                // Attached sessions get their card from the app-server request that follows.
                // Otherwise hold the hook for an inline allow/deny; Codex shows its own prompt only
                // after this hook returns, so the shell releases it as soon as the user is looking.
                if !s.inline {
                    let mut a = attention(attention_id, tool, &p["tool_input"], now, None);
                    a.note = p["tool_input"]["description"].as_str().map(str::to_string);
                    a.can_allow_session = false;
                    a.releasable = true;
                    s.pending.push(a);
                    s.set(State::NeedsInput, now);
                    return Some(attention_id);
                }
            }
            "Interrupt" => {
                clear_pending(s, replies);
                s.set(State::Idle, now);
            }
            "PermissionRequest" if tool == "ExitPlanMode" && agent_id.is_none() => {
                // Claude ignores a hook's allow for its plan card (CLI and desktop alike): only its own
                // UI can accept the plan, so hand off and let the hook return without a decision.
                let input = &p["tool_input"];
                let request_id = p["tool_use_id"].as_str().unwrap_or_default();
                if (request_id.is_empty() && s.pending.iter().any(|a| a.tool == tool && a.input == *input))
                    || (!request_id.is_empty() && s.plans.iter().any(|plan| plan.item_id == request_id)) {
                    return None;
                }
                for plan in &mut s.plans {
                    if plan.status == "ready" { plan.status = "superseded"; }
                }
                s.pending.retain(|a| a.tool != "ExitPlanMode");
                let markdown = input["plan"].as_str().unwrap_or_default().to_string();
                s.plans.push(ObservedPlan {
                    version: s.plans.last().map_or(1, |plan| plan.version + 1),
                    status: if markdown.trim().is_empty() { "unavailable" } else { "ready" },
                    markdown, item_id: request_id.into(), turn_id: String::new(),
                    completed: true, attention_id,
                });
                s.pending.push(Attention {
                    held: false,
                    can_allow_session: false,
                    ..attention(attention_id, tool, input, now, None)
                });
                s.set(State::NeedsInput, now);
            }
            "PermissionRequest" => {
                let subagent = agent_id.map(|aid| {
                    s.subagents.iter().find(|a| a.id == aid).map(|a| a.kind.clone())
                        .unwrap_or_else(|| p["agent_type"].as_str().unwrap_or("Subagent").to_string())
                });
                s.pending.push(attention(attention_id, tool, &p["tool_input"], now, subagent));
                s.set(State::NeedsInput, now);
                return Some(attention_id);
            }
            "PostToolUse" if tool == NEXT_STEP_TOOL && agent_id.is_none() => {
                // The desktop app's next-step box: answered in the app, so the card only hands off.
                let ask = p["tool_input"]["ask"].as_str().unwrap_or_default();
                let offers_pr = p["tool_input"]["actions"].as_array().is_some_and(|a| a.iter().any(|x| x["action"] == "create_pr"));
                s.pr_offer = offers_pr.then(|| p["tool_input"]["recap"].as_str().unwrap_or_default().to_string());
                s.next_step = (!ask.is_empty()).then(|| Attention {
                    kind: "question".into(),
                    detail: String::new(),
                    questions: vec![Question {
                        id: String::new(),
                        question: ask.into(),
                        header: String::new(),
                        options: vec![],
                        multi_select: false,
                        allows_other: false,
                        secret: false,
                    }],
                    can_allow_session: false,
                    held: false,
                    note: p["tool_input"]["recap"].as_str().map(str::to_string),
                    ..attention(attention_id, tool, &Value::Null, now, None)
                });
            }
            "PostToolUse" | "PostToolUseFailure" => {
                // Answered in the terminal: free the hook that is still waiting on us.
                // The tool's input may gain fields by now (AskUserQuestion adds "answers"), so match
                // when everything the request had is unchanged.
                let post = &p["tool_input"];
                let same = |a: &Attention| {
                    a.tool == tool
                        && match (a.input.get("command"), post.get("command")) {
                            (Some(x), Some(y)) => x == y,
                            _ => a.input.as_object().filter(|m| !m.is_empty()).map_or(a.input == *post, |m| m.iter().all(|(k, v)| post.get(k) == Some(v))),
                        }
                };
                // Failing that, a field may be missing but none may differ: the desktop's ExitPlanMode
                // completes without the plan its approval carried, while a parallel `ls` must not
                // clear a pending `rm`. A plan approval is one at a time and its plan may be edited.
                let fits = |a: &Attention| {
                    a.tool == tool && (tool == "ExitPlanMode" || a.input.as_object().filter(|m| !m.is_empty())
                        .is_some_and(|m| m.iter().all(|(k, v)| post.get(k).is_none_or(|p| p == v))))
                };
                // One call can have both a permission card and a desktop-prompt handoff: clear one of each.
                let hook = |a: &Attention| a.channel == Channel::Hook;
                let mut gone: Vec<usize> = [true, false].iter()
                    .filter_map(|&held| s.pending.iter().position(|a| hook(a) && a.held == held && same(a)))
                    .collect();
                if gone.is_empty() {
                    gone.extend(s.pending.iter().position(|a| hook(a) && fits(a)));
                }
                gone.sort_unstable();
                for i in gone.into_iter().rev() {
                    let a = s.pending.remove(i);
                    if a.held {
                        replies.push((a.id, String::new()));
                    }
                }
                if s.pending.is_empty() && s.state == State::NeedsInput {
                    s.set(State::Working, now);
                }
            }
            "Stop" => {
                let proposals: Vec<_> = s.pending.iter().filter(|a| a.kind == "plan").cloned().collect();
                clear_pending(s, replies);
                s.pending.extend(proposals);
                let running = p["background_tasks"]
                    .as_array()
                    .map_or(0, |t| t.iter().filter(|t| t["status"] == "running").count());
                if running > 0 {
                    s.activity = format!("Waiting for {running} agent{}", if running == 1 { "" } else { "s" });
                }
                if let Some(a) = s.next_step.take() {
                    s.pending.push(a);
                    s.set(State::NeedsInput, now);
                } else if s.pending.iter().any(|a| a.kind == "plan") {
                    s.set(State::NeedsInput, now);
                } else if running > 0 {
                    s.set(State::Working, now);
                } else {
                    s.set(State::Finished, now);
                }
            }
            "StopFailure" => {
                clear_pending(s, replies);
                s.set(State::Error, now);
            }
            _ => {}
        }
        // Hook resolution reveals request liveness, not the user's decision.
        // Keep the complete proposal in history without inferring acceptance.
        if s.agent == "claude" {
            for plan in &mut s.plans {
                if plan.status == "ready" && !s.pending.iter().any(|a| a.id == plan.attention_id) {
                    plan.status = "unavailable";
                }
            }
        }
        None
    }

    fn take(&mut self, id: u64) -> Option<(usize, Attention)> {
        for (si, s) in self.sessions.iter_mut().enumerate() {
            if let Some(i) = s.pending.iter().position(|a| a.id == id) {
                return Some((si, s.pending.remove(i)));
            }
        }
        None
    }

    fn after_resolve(&mut self, si: usize, now: Millis) {
        let s = &mut self.sessions[si];
        if s.pending.is_empty() && s.state == State::NeedsInput {
            s.set(State::Working, now);
        }
    }

    /// The user answered from the island. Unknown / already-resolved ids are ignored.
    pub fn answer(&mut self, id: u64, answer: Answer, now: Millis) {
        let Some((si, a)) = self.take(id) else { return };
        if a.held {
            match &a.channel {
                Channel::Hook => self.replies.push((id, reply_for(&a, &answer))),
                Channel::AppServer { conn, request_id } => {
                    self.appserver_replies.push((*conn, json!({"id": request_id, "result": codex_result(&a, &answer)})))
                }
            }
        }
        self.after_resolve(si, now);
    }

    /// The waiting hook disappeared (the agent cancelled it, e.g. Esc in the terminal).
    pub fn hook_gone(&mut self, id: u64, now: Millis) {
        if let Some((si, _)) = self.take(id) {
            self.after_resolve(si, now);
        }
    }

    /// Give a held, releasable item back to the agent's own UI (empty reply); the card stays as a handoff.
    pub fn release(&mut self, id: u64) {
        for s in &mut self.sessions {
            for a in s.pending.iter_mut().filter(|a| a.id == id && a.held && a.releasable && a.channel == Channel::Hook) {
                a.held = false;
                self.replies.push((id, String::new()));
            }
        }
    }

    /// Stop waiting on this item's hook (it was released empty); the card stays as a handoff.
    pub fn detach(&mut self, id: u64) {
        for s in &mut self.sessions {
            for a in s.pending.iter_mut().filter(|a| a.id == id) {
                a.held = false;
            }
        }
    }

    /// The session is (or no longer is) subscribed on a Codex app-server connection.
    pub fn set_attached(&mut self, agent: &str, id: &str, conn: Option<u64>) {
        if let Some(s) = self.find(agent, id) {
            s.inline = conn.is_some();
            s.conn = conn;
        }
    }

    /// Terminal identity and PID resolved from the agent's own process (Codex hooks run in the daemon).
    pub fn set_identity(&mut self, agent: &str, id: &str, terminal: Terminal, pid: Option<i32>) {
        if let Some(s) = self.find(agent, id) {
            s.terminal = terminal;
            s.pid = pid;
            s.identity_locked = true;
        }
    }

    /// One JSON-RPC message from a Codex app-server connection (request or notification).
    pub fn appserver_message(&mut self, conn: u64, m: &Value, now: Millis) {
        let params = &m["params"];
        let method = m["method"].as_str().unwrap_or_default();
        if method == "account/rateLimits/updated" {
            self.codex_rate_limits(&params["rateLimits"], now);
            return;
        }
        let thread = params["threadId"].as_str().unwrap_or_default().to_string();
        let Some(si) = self.sessions.iter().position(|s| s.agent == "codex" && s.id == thread) else { return };
        if self.sessions[si].conn != Some(conn) { return; }
        if method == "turn/started" {
            let Some(turn_id) = params["turn"]["id"].as_str() else { return };
            let s = &mut self.sessions[si];
            for plan in s.plans.iter_mut().filter(|p| p.turn_id != turn_id) {
                match plan.status {
                    "ready" => plan.status = "superseded",
                    "writing" => plan.status = "unavailable",
                    _ => {}
                }
            }
            s.pending.retain(|a| a.kind != "plan");
            return;
        }
        // Progress checklists (turn/plan/updated) are deliberately not proposals.
        if method == "item/plan/delta" || (matches!(method, "item/started" | "item/completed") && params["item"]["type"] == "plan") {
            let item_id = if method == "item/plan/delta" { params["itemId"].as_str() } else { params["item"]["id"].as_str() };
            let Some((item_id, turn_id)) = item_id.zip(params["turnId"].as_str()).filter(|(i, t)| !i.is_empty() && !t.is_empty()) else { return };
            let s = &mut self.sessions[si];
            let index = match s.plans.iter().position(|p| p.item_id == item_id && p.turn_id == turn_id) {
                Some(i) => i,
                None => {
                    self.next_id += 1;
                    let version = s.plans.last().map_or(1, |p| p.version + 1);
                    for plan in &mut s.plans {
                        if plan.status == "ready" { plan.status = "superseded"; }
                    }
                    s.pending.retain(|a| a.kind != "plan");
                    s.plans.push(ObservedPlan { version, markdown: String::new(), status: "writing", item_id: item_id.into(), turn_id: turn_id.into(), completed: false, attention_id: self.next_id });
                    s.plans.len() - 1
                }
            };
            let plan = &mut s.plans[index];
            if plan.status != "writing" { return; }
            if method == "item/completed" {
                plan.markdown = params["item"]["text"].as_str().unwrap_or_default().into();
                plan.completed = true;
            } else if !plan.completed {
                if method == "item/plan/delta" {
                    plan.markdown.push_str(params["delta"].as_str().unwrap_or_default());
                } else if let Some(text) = params["item"]["text"].as_str() {
                    plan.markdown = text.into();
                }
            }
            s.last_event = now;
            return;
        }
        if method == "turn/completed" {
            let turn = &params["turn"];
            let Some(turn_id) = turn["id"].as_str() else { return };
            let s = &mut self.sessions[si];
            let last_version = s.plans.last().map(|p| p.version);
            for plan in s.plans.iter_mut().filter(|p| p.turn_id == turn_id && p.status == "writing") {
                plan.status = if turn["status"] == "completed" && plan.completed && !plan.markdown.trim().is_empty() {
                    if Some(plan.version) == last_version { "ready" } else { "superseded" }
                } else { "unavailable" };
                if plan.status == "ready" {
                    let mut a = attention(plan.attention_id, "CodexPlan", &json!({"plan":plan.markdown}), now, None);
                    a.kind = "plan".into();
                    a.title = "Review plan".into();
                    a.detail = plan.markdown.clone();
                    a.held = false;
                    a.can_allow_session = false;
                    s.pending.push(a);
                }
            }
            if s.plans.iter().any(|p| p.turn_id == turn_id && p.status == "ready") { s.set(State::NeedsInput, now); }
            s.last_event = now;
            return;
        }
        if method == "serverRequest/resolved" {
            let rid = &params["requestId"];
            let s = &mut self.sessions[si];
            s.pending.retain(|a| !matches!(&a.channel, Channel::AppServer { conn: c, request_id } if *c == conn && request_id == rid));
            self.after_resolve(si, now);
            return;
        }
        if method == "item/started" && params["item"]["type"] == "fileChange" {
            let item = &params["item"];
            let changes = item["changes"].as_array().cloned().unwrap_or_default();
            let mut diff = DiffPreview { added: 0, removed: 0, text: String::new() };
            for c in &changes {
                let text = c["diff"].as_str().unwrap_or_default();
                for l in text.lines() {
                    if l.starts_with('+') && !l.starts_with("+++") { diff.added += 1 }
                    if l.starts_with('-') && !l.starts_with("---") { diff.removed += 1 }
                }
                diff.text.push_str(&format!("{}\n{text}\n", c["path"].as_str().unwrap_or_default()));
            }
            let title = match changes.as_slice() {
                [one] => format!("Edit {}", basename(&one["path"])),
                many => format!("Edit {} files", many.len()),
            };
            self.sessions[si].file_changes.insert(item["id"].as_str().unwrap_or_default().to_string(), (title, diff));
            return;
        }
        let Some(request_id) = m.get("id").cloned() else { return };
        self.next_id += 1;
        let id = self.next_id;
        let s = &mut self.sessions[si];
        let mut a = Attention {
            id,
            tool: method.to_string(),
            input: params.clone(),
            since: now,
            kind: "approval".into(),
            title: String::new(),
            detail: String::new(),
            diff: None,
            questions: vec![],
            can_allow_session: true,
            held: true,
            subagent: None,
            note: params["reason"].as_str().map(str::to_string),
            releasable: false,
            channel: Channel::AppServer { conn, request_id },
        };
        match method {
            "item/commandExecution/requestApproval" => {
                a.title = "Run command".into();
                a.detail = params["commandActions"][0]["command"].as_str().or(params["command"].as_str()).unwrap_or_default().into();
            }
            "item/fileChange/requestApproval" => {
                let (title, diff) = s.file_changes.get(params["itemId"].as_str().unwrap_or_default()).cloned()
                    .unwrap_or(("Edit files".into(), DiffPreview { added: 0, removed: 0, text: String::new() }));
                a.title = title;
                a.diff = (!diff.text.is_empty()).then_some(diff);
            }
            "item/tool/requestUserInput" => {
                a.kind = "question".into();
                a.title = "Question".into();
                a.can_allow_session = false;
                a.questions = params["questions"].as_array().into_iter().flatten().map(|q| Question {
                    id: q["id"].as_str().unwrap_or_default().into(),
                    question: q["question"].as_str().unwrap_or_default().into(),
                    header: q["header"].as_str().unwrap_or_default().into(),
                    options: q["options"].as_array().into_iter().flatten().map(|o| QuestionOption {
                        label: o["label"].as_str().unwrap_or_default().into(),
                        description: o["description"].as_str().unwrap_or_default().into(),
                    }).collect(),
                    multi_select: false,
                    allows_other: q["isOther"].as_bool().unwrap_or(false) || q["options"].is_null(),
                    secret: q["isSecret"].as_bool().unwrap_or(false),
                }).collect();
            }
            _ => return, // other request kinds stay with Codex's own UI
        }
        s.pending.push(a);
        s.set(State::NeedsInput, now);
    }

    /// The app-server connection went away: its inline cards can only hand off now.
    pub fn appserver_closed(&mut self, conn: u64) {
        for s in self.sessions.iter_mut().filter(|s| s.conn == Some(conn)) {
            s.inline = false;
            s.conn = None;
            for plan in &mut s.plans {
                if plan.status == "writing" { plan.status = "unavailable"; }
            }
        }
        for s in &mut self.sessions {
            for a in &mut s.pending {
                if matches!(a.channel, Channel::AppServer { conn: c, .. } if c == conn) {
                    a.held = false;
                    a.channel = Channel::Hook;
                }
            }
        }
    }

    /// Rate limits from a Codex rollout `token_count` line (used when no app-server is attached).
    pub fn codex_rollout_rate_limits(&mut self, line: &Value, now: Millis) {
        let rl = &line["payload"]["rate_limits"];
        let windows: Vec<LimitWindow> = [&rl["primary"], &rl["secondary"]]
            .into_iter()
            .filter_map(|w| window(w["used_percent"].as_f64()?, w["window_minutes"].as_u64()?, w["resets_at"].as_u64()?, now))
            .collect();
        if !windows.is_empty() {
            self.usage.codex = Some(AgentUsage { observed_at: now, windows, credits: None });
        }
    }

    /// Codex's `rateLimits` object, from `account/rateLimits/read` or its update notification.
    pub fn codex_rate_limits(&mut self, rl: &Value, now: Millis) {
        let windows: Vec<LimitWindow> = [&rl["primary"], &rl["secondary"]]
            .into_iter()
            .filter_map(|w| window(w["usedPercent"].as_f64()?, w["windowDurationMins"].as_u64()?, w["resetsAt"].as_u64()?, now))
            .collect();
        if !windows.is_empty() {
            self.usage.codex = Some(AgentUsage { observed_at: now, windows, credits: None });
        }
    }

    /// Claude Code's own answer to a `get_usage` request: the plan's windows read live from its usage
    /// endpoint, and the credits spent past them. Returns false when the answer held no windows.
    pub fn claude_usage(&mut self, r: &Value, now: Millis) -> bool {
        let windows: Vec<LimitWindow> = [("five_hour", "5h"), ("seven_day", "7d")]
            .iter()
            .filter_map(|(key, label)| {
                let w = &r["rate_limits"][key];
                Some(LimitWindow {
                    label: label.to_string(),
                    used_percent: w["utilization"].as_f64()?,
                    resets_at: iso_millis(w["resets_at"].as_str()?)?,
                })
            })
            .filter(|w| w.resets_at > now)
            .collect();
        if windows.is_empty() {
            return false;
        }
        let x = &r["rate_limits"]["extra_usage"];
        let credits = match (x["is_enabled"].as_bool(), x["used_credits"].as_f64()) {
            (Some(true), Some(used)) if used > 0.0 => Some(Credits {
                observed_at: now,
                used,
                limit: x["monthly_limit"].as_f64(),
                currency: x["currency"].as_str().filter(|c| !c.is_empty()).unwrap_or("USD").to_string(),
            }),
            _ => None,
        };
        self.usage.claude = Some(AgentUsage { observed_at: now, windows, credits });
        true
    }

    /// Usage saved by an earlier run, so a restart shows the last numbers and their age instead of nothing.
    /// Windows that reset while the app wasn't running are dropped.
    pub fn restore_usage(&mut self, saved: &str, now: Millis) {
        let Ok(mut u) = serde_json::from_str::<Usage>(saved) else { return };
        for a in [&mut u.claude, &mut u.codex] {
            if let Some(x) = a {
                x.windows.retain(|w| now < w.resets_at);
                if x.windows.is_empty() { *a = None }
            }
        }
        self.usage_saved = u.clone();
        self.usage = u;
    }

    fn saved_sessions(&self, now: Millis, volatile: bool) -> SavedSessions {
        let sessions = self.sessions.iter()
            .filter(|s| !matches!(s.state, State::Ended | State::Error))
            .map(|s| SavedSession {
                id: s.id.clone(), agent: s.agent.clone(), cwd: s.cwd.clone(), project: s.project.clone(),
                project_root: s.project_root.clone(), state: s.state,
                activity: if volatile { String::new() } else { s.activity.clone() },
                since: if volatile { 0 } else { s.since },
                pid: s.pid, terminal: s.terminal.clone(),
                last_event: if volatile { 0 } else { s.last_event },
                transcript_path: s.transcript_path.clone(), codex_home: s.codex_home.clone(),
            })
            .collect();
        SavedSessions { saved_at: if volatile { 0 } else { now }, sessions }
    }

    /// The live sessions to write to disk, only when one appeared, went away or changed state or process.
    /// Activity text and timestamps change with every tool call, so they never trigger a write by themselves.
    pub fn sessions_to_save(&mut self, now: Millis) -> Option<String> {
        let key = serde_json::to_string(&self.saved_sessions(now, true)).ok()?;
        if key == self.sessions_saved && now < self.sessions_saved_at + SAVED_REFRESH {
            return None;
        }
        self.sessions_saved = key;
        self.sessions_saved_at = now;
        serde_json::to_string(&self.saved_sessions(now, false)).ok()
    }

    /// Sessions listed by an earlier run, so a quit or crash doesn't make them vanish from the list.
    /// They are what the island last knew: an agent that kept running reports again on its next event, and one
    /// that exited is caught by its process (or goes stale). Nothing is invented: a turn that was waiting on an
    /// answer shows as working, and a finished-but-unseen one as idle, so a restart never chimes or asks.
    pub fn restore_sessions(&mut self, saved: &str, now: Millis) {
        let Ok(saved) = serde_json::from_str::<SavedSessions>(saved) else { return };
        let pid_trusted = now.saturating_sub(saved.saved_at) < SAVED_PID_TRUST;
        for r in saved.sessions {
            if self.sessions.iter().any(|s| s.id == r.id && s.agent == r.agent) {
                continue;
            }
            let state = match r.state {
                State::NeedsInput => State::Working,
                State::Finished => State::Idle,
                other => other,
            };
            self.sessions.push(Session {
                id: r.id, agent: r.agent, cwd: r.cwd, project: r.project, project_root: r.project_root,
                state, activity: r.activity, since: r.since, pending: vec![], plans: vec![], subagents: vec![],
                pid: r.pid.filter(|_| pid_trusted), terminal: r.terminal, last_event: r.last_event, inline: false,
                conn: None, identity_locked: false, file_changes: BTreeMap::new(), next_step: None, pr_offer: None,
                transcript_path: r.transcript_path, codex_home: r.codex_home,
            });
        }
        // What is on disk already says this; only a change from here needs writing.
        self.sessions_saved = serde_json::to_string(&self.saved_sessions(now, true)).unwrap_or_default();
        self.sessions_saved_at = saved.saved_at;
    }

    /// The usage to write to disk, when it changed in a way worth keeping: different numbers, or the same
    /// numbers read again 5 minutes later (so a restart shows an honest age). The status line reports every
    /// few seconds while Claude Code runs; this keeps those reports from becoming writes.
    pub fn usage_to_save(&mut self) -> Option<String> {
        let worth = |now: &Option<AgentUsage>, saved: &Option<AgentUsage>| match (now, saved) {
            (Some(n), Some(s)) => n.windows != s.windows || n.credits != s.credits || n.observed_at >= s.observed_at + USAGE_RESAVE,
            (None, None) => false,
            _ => true,
        };
        if !worth(&self.usage.claude, &self.usage_saved.claude) && !worth(&self.usage.codex, &self.usage_saved.codex) {
            return None;
        }
        self.usage_saved = self.usage.clone();
        serde_json::to_string(&self.usage).ok()
    }

    pub fn take_appserver_replies(&mut self) -> Vec<(u64, Value)> {
        std::mem::take(&mut self.appserver_replies)
    }

    /// Replies owed to waiting hooks since the last call.
    pub fn take_replies(&mut self) -> Vec<(u64, String)> {
        std::mem::take(&mut self.replies)
    }

    fn find(&mut self, agent: &str, id: &str) -> Option<&mut Session> {
        self.sessions.iter_mut().find(|s| s.agent == agent && s.id == id)
    }

    /// The user looked at the session (jumped to it, or its row was visible in the panel).
    pub fn viewed(&mut self, agent: &str, id: &str, now: Millis) {
        if let Some(s) = self.find(agent, id) {
            s.dismiss_next_step(now);
            if s.state == State::Finished {
                s.set(State::Idle, now);
            }
        }
    }

    pub fn dismiss_next_step(&mut self, agent: &str, id: &str, now: Millis) {
        if let Some(s) = self.find(agent, id) {
            s.dismiss_next_step(now);
        }
    }

    /// A row may have been replaced by a newer completion while the UI event was in flight.
    pub fn viewed_completion(&mut self, agent: &str, id: &str, since: Millis, now: Millis) {
        if self.find(agent, id).is_some_and(|s| s.state == State::Finished && s.since == since) {
            self.viewed(agent, id, now);
        }
    }

    pub fn process_exited(&mut self, pid: i32, now: Millis) {
        for s in self.sessions.iter_mut().filter(|s| s.pid == Some(pid)) {
            let mid_turn = matches!(s.state, State::Working | State::NeedsInput);
            if !matches!(s.state, State::Ended | State::Error) {
                clear_pending(s, &mut self.replies);
                s.set(if mid_turn { State::Error } else { State::Ended }, now);
            }
        }
    }

    /// Apply time-based transitions. Call at (or after) `next_deadline()`.
    pub fn tick(&mut self, now: Millis) {
        for s in &mut self.sessions {
            if unwatched(s) && now >= s.last_event + STALE_AFTER {
                s.state = State::Stale;
                s.since = s.last_event + STALE_AFTER;
            }
            s.subagents.retain(|a| !(a.done && now >= a.since + SUBAGENT_FADE));
        }
        for u in [&mut self.usage.claude, &mut self.usage.codex] {
            if let Some(a) = u {
                a.windows.retain(|w| now < w.resets_at);
                if a.windows.is_empty() {
                    *u = None;
                }
            }
        }
        self.sessions.retain(|s| match s.state {
            State::Ended | State::Error => now < s.since + ENDED_GRACE,
            State::Stale => now < s.since + STALE_DROP,
            _ => true,
        });
    }

    /// The earliest moment `tick` could change something; `None` = nothing scheduled.
    pub fn next_deadline(&self) -> Option<Millis> {
        let mut d: Vec<Millis> = vec![];
        for s in &self.sessions {
            match s.state {
                State::Ended | State::Error => d.push(s.since + ENDED_GRACE),
                State::Stale => d.push(s.since + STALE_DROP),
                _ if unwatched(s) => d.push(s.last_event + STALE_AFTER),
                _ => {}
            }
            d.extend(s.subagents.iter().filter(|a| a.done).map(|a| a.since + SUBAGENT_FADE));
        }
        for u in [&self.usage.claude, &self.usage.codex].into_iter().flatten() {
            d.extend(u.windows.iter().map(|w| w.resets_at));
        }
        d.into_iter().min()
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            sessions: self.sessions.clone(),
            attention: self.sessions.iter().map(|s| s.pending.len()).sum(),
            usage: self.usage.clone(),
        }
    }
}

fn attention(id: u64, tool: &str, input: &Value, now: Millis, subagent: Option<String>) -> Attention {
    let file = |v: &Value| basename(v).to_string();
    let path = input["file_path"].as_str().or(input["notebook_path"].as_str()).unwrap_or_default().to_string();
    let compact = || {
        let t = input.to_string();
        if t.chars().count() > 300 { format!("{}…", t.chars().take(300).collect::<String>()) } else { t }
    };
    let (kind, title, detail) = match tool {
        "AskUserQuestion" => ("question", "Question".to_string(), String::new()),
        "Bash" => ("approval", "Run command".to_string(), input["command"].as_str().unwrap_or_default().to_string()),
        "Edit" | "MultiEdit" => ("approval", format!("Edit {}", file(&input["file_path"])), path),
        "Write" => {
            let verb = if std::path::Path::new(&path).exists() { "Write" } else { "Create" };
            ("approval", format!("{verb} {}", file(&input["file_path"])), path)
        }
        "NotebookEdit" => ("approval", format!("Edit notebook {}", file(&input["notebook_path"])), path),
        "WebFetch" => {
            let url = input["url"].as_str().unwrap_or_default();
            ("approval", format!("Fetch {}", url.split("://").nth(1).unwrap_or(url).split('/').next().unwrap_or_default()), url.to_string())
        }
        "ExitPlanMode" => ("approval", "Start on this plan".to_string(), input["plan"].as_str().unwrap_or_default().to_string()),
        t if t.starts_with("mcp__") => {
            let mut parts = t.splitn(3, "__").skip(1);
            let (server, name) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
            ("approval", format!("Use {name} ({server})"), compact())
        }
        t => ("approval", format!("Use {t}"), compact()),
    };
    let questions = input["questions"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|q| Question {
            question: q["question"].as_str().unwrap_or_default().into(),
            header: q["header"].as_str().unwrap_or_default().into(),
            options: q["options"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|o| QuestionOption {
                    label: o["label"].as_str().unwrap_or_default().into(),
                    description: o["description"].as_str().unwrap_or_default().into(),
                })
                .collect(),
            multi_select: q["multiSelect"].as_bool().unwrap_or(false),
            id: String::new(),
            allows_other: true,
            secret: false,
        })
        .collect();
    Attention {
        id,
        tool: tool.into(),
        input: input.clone(),
        since: now,
        kind: kind.into(),
        title,
        detail,
        diff: diff::preview(tool, input),
        questions,
        can_allow_session: kind == "approval" && tool != "ExitPlanMode",
        held: true,
        subagent,
        note: None,
        releasable: false,
        channel: Channel::Hook,
    }
}

/// Milliseconds since the epoch for an ISO 8601 timestamp such as `2026-12-01T18:00:00.123+00:00` or `...Z`.
pub fn iso_millis(t: &str) -> Option<Millis> {
    let b = t.as_bytes();
    let num = |r: std::ops::Range<usize>| -> Option<i64> { t.get(r)?.parse().ok() };
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || !matches!(b[10], b'T' | b' ') || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let (y, mo, d, h, mi, s) = (num(0..4)?, num(5..7)?, num(8..10)?, num(11..13)?, num(14..16)?, num(17..19)?);
    let mut i = 19;
    let mut ms = 0i64;
    if b.get(i) == Some(&b'.') {
        let start = i + 1;
        i = start;
        while b.get(i).is_some_and(u8::is_ascii_digit) { i += 1; }
        let frac = t.get(start..i.min(start + 3))?;
        ms = format!("{frac:0<3}").parse().ok()?;
    }
    let offset = match b.get(i) {
        None | Some(b'Z') | Some(b'z') => 0,
        Some(sign @ (b'+' | b'-')) => {
            let hhmm = t.get(i + 1..)?.replace(':', "");
            if hhmm.len() != 4 { return None }
            let (oh, om): (i64, i64) = (hhmm[..2].parse().ok()?, hhmm[2..].parse().ok()?);
            (oh * 60 + om) * 60 * if *sign == b'+' { 1 } else { -1 }
        }
        _ => return None,
    };
    // Days from the civil date (Howard Hinnant's algorithm).
    let (y, mo) = if mo <= 2 { (y - 1, mo + 9) } else { (y, mo - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * mo + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    let secs = days * 86_400 + h * 3600 + mi * 60 + s - offset;
    Millis::try_from(secs * 1000 + ms).ok()
}

fn window(used: f64, minutes: u64, resets_secs: u64, now: Millis) -> Option<LimitWindow> {
    let label = match minutes {
        300 => "5h".to_string(),
        10080 => "wk".to_string(),
        m if m % 1440 == 0 => format!("{}d", m / 1440),
        m => format!("{}h", (m + 59) / 60),
    };
    let resets_at = resets_secs * 1000;
    (resets_at > now).then_some(LimitWindow { label, used_percent: used, resets_at })
}

/// JSON-RPC result for a Codex app-server request.
fn codex_result(a: &Attention, answer: &Answer) -> Value {
    match answer {
        Answer::Allow => json!({"decision": "accept"}),
        Answer::AllowSession => json!({"decision": "acceptForSession"}),
        Answer::Deny => json!({"decision": "decline"}),
        Answer::Answers(map) => {
            let answers: serde_json::Map<String, Value> = a
                .questions
                .iter()
                .filter_map(|q| map.get(&q.question).map(|v| (q.id.clone(), json!({"answers": [v]}))))
                .collect();
            json!({"answers": answers})
        }
    }
}

/// Exact stdout for the agent's waiting hook.
fn reply_for(a: &Attention, answer: &Answer) -> String {
    let decision = match answer {
        Answer::Allow => json!({"behavior": "allow"}),
        Answer::Deny => json!({"behavior": "deny", "message": "Denied from Agent Island"}),
        Answer::AllowSession => {
            let mut rule = json!({"toolName": a.tool});
            if a.tool == "Bash" {
                rule["ruleContent"] = a.input["command"].clone();
            }
            json!({"behavior": "allow", "updatedPermissions": [
                {"type": "addRules", "rules": [rule], "behavior": "allow", "destination": "session"}]})
        }
        Answer::Answers(map) => {
            let mut input = a.input.clone();
            input["answers"] = json!(map);
            json!({"behavior": "allow", "updatedInput": input})
        }
    };
    json!({"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": decision}}).to_string()
}

fn basename(path: &Value) -> &str {
    path.as_str().unwrap_or_default().rsplit(std::path::is_separator).next().unwrap_or_default()
}

/// "Editing auth.ts", "Run the test suite" (Claude's own command description), "Running `npm test`", ...
pub fn activity_label(tool: &str, input: &Value) -> String {
    match tool {
        "Bash" => {
            // Claude writes a plain-language description of each command; it reads better than the raw command.
            let described = input["description"].as_str().unwrap_or_default().lines().next().unwrap_or_default().trim();
            if !described.is_empty() {
                return described.to_string();
            }
            let cmd = input["command"].as_str().unwrap_or_default().lines().next().unwrap_or_default();
            const MAX: usize = 32;
            if cmd.chars().count() > MAX {
                format!("Running `{}…`", cmd.chars().take(MAX).collect::<String>().trim_end())
            } else {
                format!("Running `{cmd}`")
            }
        }
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => {
            format!("Editing {}", basename(input.get("file_path").or(input.get("notebook_path")).unwrap_or(&Value::Null)))
        }
        "Read" => format!("Reading {}", basename(&input["file_path"])),
        "Grep" | "Glob" | "LS" => "Searching".into(),
        "WebSearch" => "Searching the web".into(),
        "WebFetch" => {
            let url = input["url"].as_str().unwrap_or_default();
            let host = url.split("://").nth(1).unwrap_or(url).split('/').next().unwrap_or_default();
            format!("Fetching {host}")
        }
        "Agent" | "Task" => format!("Delegating to {}", input["subagent_type"].as_str().unwrap_or("an agent")),
        "AskUserQuestion" | "request_user_input" => "Asking a question".into(),
        "apply_patch" => {
            let files: Vec<&str> = input["command"].as_str().or(input["input"].as_str()).or(input.as_str()).unwrap_or_default()
                .lines().filter_map(|l| l.strip_prefix("*** Update File: ").or(l.strip_prefix("*** Add File: "))).collect();
            match files.as_slice() {
                [one] => format!("Editing {}", one.rsplit(std::path::is_separator).next().unwrap_or(one)),
                [] => "Editing files".into(),
                many => format!("Editing {} files", many.len()),
            }
        }
        "TodoWrite" => "Planning".into(),
        t if t.starts_with("mcp__") => format!("Using {}", t.split("__").nth(1).unwrap_or(t)),
        t => t.to_string(),
    }
}
