//! The conversation screen: an island chat or a session's history in a read-only RichEdit, the held
//! approval or question of the turn, and the composer. The transcript is pulled by revision on a timer
//! while the screen is open; replies come back to the host as `WM_REPLY` and land in `reply`.
use super::app::{self, App, Conversation, Screen};
use super::panel::{self, Act, Field, Frame, Look};
use super::util::{Font, color};
use crate::ask::{self, Picks};
use crate::rtf::{self, Entry, View};
use crate::turn::{AgentOptions, Turn, effort_label};
use std::collections::HashMap;
use serde_json::{Value, json};
use std::cell::RefCell;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

/// Reply tags for core calls made from the panel.
pub mod tag {
    pub const CHATS: u32 = 1;
    pub const TRANSCRIPT: u32 = 2;
    pub const START: u32 = 3;
    pub const HISTORY: u32 = 4;
    pub const DONE: u32 = 5;
    /// A live Codex usage read; the core folds the result into the next snapshot.
    pub const USAGE: u32 = 6;
    /// The installed CLIs' model menus (`chatOptions`).
    pub const OPTIONS: u32 = 7;
}

/// `Act::Custom` codes for this screen.
mod code {
    pub const SEND: u32 = 1;
    pub const STOP: u32 = 2;
    pub const DELETE: u32 = 3;
    pub const ALLOW: u32 = 4;
    pub const DENY: u32 = 5;
    pub const AGENT: u32 = 6;
    pub const FOLDER: u32 = 7;
    pub const IMPLEMENT: u32 = 8;
    pub const REVISE: u32 = 9;
    pub const REJECT: u32 = 10;
    pub const HANDOFF: u32 = 11;
    pub const HANDOFF_CANCEL: u32 = 12;
    pub const MODE: u32 = 13;
    pub const MODEL: u32 = 14;
    pub const EFFORT: u32 = 15;
    pub const FAST: u32 = 16;
    pub const RETRY: u32 = 17;
    pub const SIGN_IN: u32 = 18;
    pub const SUBMIT: u32 = 19;
    pub const SKIP: u32 = 20;
    pub const COMMANDS: u32 = 21;
    pub const ULTRACODE: u32 = 22;
    pub const IMAGE: u32 = 23;
    pub const IMAGES_CLEAR: u32 = 24;
    /// Queued message `n`: send it now (`STEER + n`) or take it out (`UNQUEUE + n`).
    pub const STEER: u32 = 40;
    pub const UNQUEUE: u32 = 50;
    /// Option `o` of question `q` is `PICK + q * 16 + o`.
    pub const PICK: u32 = 100;
}

#[derive(Default)]
struct Convo {
    id: Option<u64>,
    entries: Vec<Entry>,
    rev: u64,
    meta: String,
    status: String,
    error: Option<String>,
    approval: Option<Value>,
    question: Option<Value>,
    plans: Vec<Value>,
    view: View,
    /// Agent and folder for a chat not yet started.
    agent: String,
    cwd: String,
    /// A call is out; don't send another poll until it returns.
    waiting: bool,
    /// A `chatStart` is out: a second Enter mustn't start another chat.
    starting: bool,
    picking: bool,
    /// Delete was pressed once; the second press deletes.
    confirm_delete: bool,
    /// The next turn's model, effort, fast mode and permission mode (Claude) or sandbox (Codex).
    turn: Turn,
    /// Each agent's model menus, as the core last read them from its CLI.
    options: HashMap<String, AgentOptions>,
    /// When the menus were last asked for, while the core is still reading them.
    options_at: i64,
    /// The core no longer knows this chat (it may have ended when the island restarted).
    disconnected: bool,
    /// The chat's error as the core last reported it; `error` also holds the panel's own messages, which
    /// a poll replaces only when the core's error changes.
    core_error: Option<String>,
    /// The core's last error from steering a queued message, tracked the same way.
    core_steer: Option<String>,
    /// Options picked on the open question card, kept until it's submitted or replaced.
    picks: Picks,
    /// Images for the next message (Claude only), as the core takes them.
    images: Vec<Value>,
    /// Messages sent while a turn runs, waiting for it to finish; one can be sent into the turn now.
    queued: Vec<Value>,
    queue_paused: bool,
    can_steer: bool,
    /// Bumped each time the screen opens or closes; a reply made for an earlier one is dropped.
    generation: u32,
}

thread_local! {
    static CONVO: RefCell<Convo> = RefCell::new(Convo::default());
}

fn with<R>(f: impl FnOnce(&mut Convo) -> R) -> Option<R> {
    CONVO.with(|c| c.try_borrow_mut().ok().map(|mut c| f(&mut c)))
}

/// A core call whose reply belongs to this opening of the screen.
fn call(req: Value, t: u32) {
    let generation = with(|c| c.generation).unwrap_or(0);
    super::call(req, t | (generation << 8));
}

/// Start a new generation with everything else reset.
fn reset(agent: String, cwd: String) {
    with(|c| {
        let generation = c.generation.wrapping_add(1) & 0x00FF_FFFF;
        *c = Convo { agent, cwd, generation, ..Default::default() };
    });
}

fn home() -> String {
    std::env::var("USERPROFILE").unwrap_or_default()
}

/// The screen was opened: reset, then find or start the conversation behind it.
pub fn opened() {
    let screen = app::with(|a| (a.screen.clone(), history_of(a)));
    let agent = super::settings::get("composeAgent").unwrap_or_else(|| "claude".into());
    let cwd = super::settings::get("composeFolder").filter(|d| std::path::Path::new(d).is_dir()).unwrap_or_else(home);
    reset(agent, cwd);
    match screen {
        Some((Screen::Chat(Conversation::Saved(id)), _)) => {
            with(|c| c.id = Some(id));
            poll();
        }
        Some((Screen::Chat(Conversation::History(_)), Some(req))) => call(req, tag::HISTORY),
        _ => {}
    }
    with(|c| c.options_at = super::util::now_ms());
    call(json!({"op": "chatOptions", "refresh": true}), tag::OPTIONS);
    unsafe { SetTimer(panel::hwnd(), panel::TIMER_TRANSCRIPT, 700, None) };
    super::fields::set_rtf(panel::field(Field::Transcript), &rtf::transcript(&[], &View::default()), true);
    super::fields::set_text(panel::field(Field::Composer), "");
    panel::relayout();
    // A chat continued in a terminal has no composer to type into.
    let composer = panel::field(Field::Composer);
    if unsafe { windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible(composer) } != 0 {
        unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(composer) };
    }
}

/// The `chatHistory` request that opens a session's transcript.
fn history_of(a: &App) -> Option<Value> {
    let Screen::Chat(Conversation::History(key)) = &a.screen else { return None };
    let s = a.snapshot.session(key)?;
    Some(json!({"op": "chatHistory", "agent": s.agent, "cwd": s.cwd, "sessionId": s.id, "path": s.transcript_path.clone().unwrap_or_default()}))
}

pub fn closed() {
    unsafe { KillTimer(panel::hwnd(), panel::TIMER_TRANSCRIPT) };
    reset(String::new(), String::new());
}

pub fn picking() -> bool {
    with(|c| c.picking).unwrap_or(true)
}

pub fn poll() {
    let again = with(|c| {
        let now = super::util::now_ms();
        let due = c.options.values().any(|o| o.loading) && now - c.options_at >= 2_000;
        if due {
            c.options_at = now;
        }
        due
    });
    if again == Some(true) {
        call(json!({"op": "chatOptions"}), tag::OPTIONS);
    }
    let req = with(|c| {
        let id = c.id?;
        if c.waiting {
            return None;
        }
        c.waiting = true;
        Some(json!({"op": "transcript", "id": id, "since": c.rev, "metaRevision": c.meta}))
    })
    .flatten();
    if let Some(req) = req {
        call(req, tag::TRANSCRIPT);
    }
}

/// A core reply for this screen; one made for an earlier opening is dropped.
pub fn reply(t: u32, generation: u32, v: Value) {
    if with(|c| c.generation) != Some(generation) {
        return;
    }
    match t {
        tag::TRANSCRIPT => {
            if with(|c| c.waiting = false).is_some() && v.is_object() {
                // A transcript always has `rev` (and `error`, null when fine); a bare error means the core
                // no longer knows the chat.
                let lost = v.get("rev").is_none() && v["error"].is_string();
                if with(|c| std::mem::replace(&mut c.disconnected, lost)) != Some(lost) {
                    panel::relayout();
                }
                take(&v);
            }
        }
        tag::START | tag::HISTORY => {
            with(|c| c.starting = false);
            if let Some(id) = v["id"].as_u64() {
                with(|c| c.id = Some(id));
                app::with(|a| {
                    if matches!(a.screen, Screen::Compose) {
                        a.screen = Screen::Chat(Conversation::Saved(id));
                    }
                });
                super::poll_chats();
                poll();
            } else if let Some(e) = v["error"].as_str() {
                with(|c| c.error = Some(e.to_string()));
                panel::relayout();
            }
        }
        tag::OPTIONS => {
            let Ok(options) = serde_json::from_value::<HashMap<String, AgentOptions>>(v) else { return };
            let agent = app::with(|a| conversation_agent(a)).flatten();
            with(|c| {
                c.options = options;
                let agent = agent.unwrap_or_else(|| c.agent.clone());
                let o = c.options.get(&agent).cloned().unwrap_or_default();
                c.turn.fit(&o);
            });
            panel::relayout();
        }
        tag::DONE => {
            if let Some(e) = v["error"].as_str() {
                with(|c| c.error = Some(e.to_string()));
            }
            poll();
            panel::relayout();
        }
        _ => {}
    }
}

fn take(v: &Value) {
    let changed = with(|c| {
        let mut changed = false;
        if let Some(list) = v["entries"].as_array() {
            for e in list.iter().filter_map(|e| serde_json::from_value::<Entry>(e.clone()).ok()) {
                changed = true;
                match c.entries.iter_mut().find(|x| x.index == e.index) {
                    Some(x) => *x = e,
                    None => c.entries.push(e),
                }
            }
            c.entries.sort_by_key(|e| e.index);
        }
        c.rev = v["rev"].as_u64().unwrap_or(c.rev);
        let status = v["status"].as_str().unwrap_or_default().to_string();
        let error = v["error"].as_str().map(str::to_string);
        if status != c.status || error != c.core_error {
            changed = true;
        }
        c.status = status;
        if error != c.core_error {
            c.error = error.clone();
            c.core_error = error;
        }
        if let Some(m) = v["metaRevision"].as_str().filter(|m| *m != c.meta) {
            c.meta = m.to_string();
            c.approval = v.get("approval").filter(|a| !a.is_null()).cloned();
            let question = v.get("question").filter(|q| !q.is_null()).cloned();
            if question != c.question {
                c.picks.clear();
            }
            c.question = question;
            c.plans = v["plans"].as_array().cloned().unwrap_or_default();
            c.queued = v["queuedMessages"].as_array().cloned().unwrap_or_default();
            c.queue_paused = v["queuePaused"] == true;
            c.can_steer = v["canSteer"] == true;
            // A new steer error shows; once the core clears it, it goes too, unless something replaced it.
            let steer = v["steerError"].as_str().filter(|e| !e.is_empty()).map(str::to_string);
            if steer != c.core_steer {
                if steer.is_some() {
                    c.error = steer.clone();
                } else if c.error == c.core_steer {
                    c.error = None;
                }
                c.core_steer = steer;
            }
            changed = true;
        }
        if changed && c.view.earlier == 0 && c.entries.len() > 400 {
            c.view.earlier = c.entries.len() - 400;
        }
        changed
    })
    .unwrap_or(false);
    if changed {
        render(true);
        panel::relayout();
    }
}

fn render(to_end: bool) {
    let doc = with(|c| {
        let shown = &c.entries[c.view.earlier.min(c.entries.len())..];
        let mut doc = rtf::transcript(shown, &c.view);
        if let Some(p) = c.plans.last().and_then(|p| p["text"].as_str().or(p["markdown"].as_str())) {
            // The latest plan reads as its own document under the conversation.
            doc.truncate(doc.rfind('}').unwrap_or(doc.len()));
            doc.push_str(r"\pard\sa120\b Plan\b0\par ");
            doc.push_str(&rtf::markdown(p));
            doc.push('}');
        }
        doc
    });
    if let Some(doc) = doc {
        super::fields::set_rtf(panel::field(Field::Transcript), &doc, to_end);
    }
}

pub fn link(target: &str) {
    if let Some(rest) = target.strip_prefix("copy:") {
        let mut parts = rest.split(':').filter_map(|n| n.parse::<usize>().ok());
        let (Some(entry), Some(block)) = (parts.next(), parts.next()) else { return };
        let code = with(|c| c.entries.iter().find(|e| e.index == entry).and_then(|e| rtf::code_blocks(&e.text).into_iter().nth(block))).flatten();
        if let Some(code) = code {
            super::util::copy(panel::hwnd(), &code);
        }
        return;
    }
    let rerender = with(|c| {
        if target == "earlier" {
            c.view.earlier = 0;
            return true;
        }
        let Some(n) = target.strip_prefix("toggle:").and_then(|n| n.parse::<usize>().ok()) else { return false };
        if !c.view.open.remove(&n) {
            c.view.open.insert(n);
        }
        true
    })
    .unwrap_or(false);
    if rerender {
        render(false);
    }
}

pub fn edited(_text: &str) {}

/// The modes offered per agent, as the macOS fallback lists them; the first is the agent's default.
fn modes(agent: &str) -> &'static [(&'static str, &'static str)] {
    match agent {
        "codex" => &[("", "Workspace write"), ("read-only", "Read-only"), ("danger-full-access", "Full access")],
        _ => &[("", "Default"), ("plan", "Plan"), ("acceptEdits", "Accept edits"), ("auto", "Auto"), ("bypassPermissions", "Bypass permissions")],
    }
}

/// The menus for the open chat's agent, or the composer's when it hasn't started.
fn options_of(c: &Convo, agent: Option<&str>) -> AgentOptions {
    c.options.get(agent.unwrap_or(&c.agent)).cloned().unwrap_or_default()
}

/// Send the composer: start a chat, or add a turn to the open one.
pub fn send() {
    let text = super::fields::text(panel::field(Field::Composer)).trim().to_string();
    if text.is_empty() && with(|c| c.images.is_empty()).unwrap_or(true) {
        return;
    }
    // Only the new-chat screen starts a chat; a history waiting for its id sends nothing yet.
    let composing = app::with(|a| a.screen == Screen::Compose).unwrap_or(false);
    let agent = app::with(|a| conversation_agent(a)).flatten();
    let req = with(|c| match c.id {
        Some(id) => Some((json!({"op": "chatSubmit", "id": id, "text": text, "images": std::mem::take(&mut c.images), "settings": c.turn.settings(&options_of(c, agent.as_deref()))}), tag::DONE)),
        None if composing && !c.starting => {
            c.starting = true;
            Some((json!({"op": "chatStart", "agent": c.agent, "cwd": c.cwd, "text": text, "images": std::mem::take(&mut c.images), "settings": c.turn.settings(&options_of(c, None))}), tag::START))
        }
        None => None,
    })
    .flatten();
    if let Some((req, t)) = req {
        super::fields::set_text(panel::field(Field::Composer), "");
        with(|c| c.error = None);
        with(|c| c.core_error = None);
        call(req, t);
    }
}

/// A plan on a list card: open its session's conversation, where the plan is drawn.
pub fn read_plan(attention: u64) {
    let key = app::with(|a| a.snapshot.cards().into_iter().find(|(_, x)| x.id == attention).map(|(s, _)| crate::model::Key::new(&s.agent, &s.id))).flatten();
    if let Some(key) = key {
        app::with(|a| a.screen = Screen::Chat(Conversation::History(key)));
        opened();
    }
}

pub fn custom(n: u32) {
    let id = with(|c| c.id).flatten();
    if n != code::DELETE {
        with(|c| c.confirm_delete = false);
    }
    match n {
        code::SEND => send(),
        code::STOP => {
            if let Some(id) = id {
                call(json!({"op": "chatStop", "id": id}), tag::DONE);
            }
        }
        // Send the last message again, as it was; images aren't kept, as on macOS.
        code::RETRY => {
            let agent = app::with(|a| conversation_agent(a)).flatten();
            let req = with(|c| {
                let text = c.entries.iter().rev().find(|e| e.kind == "user").map(|e| e.text.clone()).filter(|t| !t.is_empty())?;
                Some(json!({"op": "chatSend", "id": c.id?, "text": text, "settings": c.turn.settings(&options_of(c, agent.as_deref()))}))
            })
            .flatten();
            match req {
                Some(req) => {
                    with(|c| (c.error, c.core_error) = (None, None));
                    call(req, tag::DONE)
                }
                None => {
                    with(|c| c.error = Some("Attach the image again and send it as a new message.".into()));
                }
            }
        }
        // Sign the CLI back in through the browser; the core then resends the turn that failed.
        code::SIGN_IN => {
            if let Some(id) = id {
                call(json!({"op": "chatLogin", "id": id}), tag::DONE);
            }
        }
        code::DELETE => {
            // The first press asks; the second deletes the chat and its transcript for good.
            let confirmed = with(|c| std::mem::replace(&mut c.confirm_delete, true)).unwrap_or(false);
            if let (Some(id), true) = (id, confirmed) {
                super::call(json!({"op": "chatDelete", "id": id}), tag::CHATS);
                app::with(|a| a.screen = Screen::List);
                closed();
            }
        }
        code::ALLOW | code::DENY => {
            let req = with(|c| c.approval.as_ref().map(|a| a["requestId"].as_str().unwrap_or_default().to_string())).flatten();
            if let (Some(id), Some(request)) = (id, req) {
                with(|c| c.approval = None);
                call(json!({"op": "chatPermission", "id": id, "requestId": request, "allow": n == code::ALLOW}), tag::DONE);
            }
        }
        code::MODE | code::MODEL | code::EFFORT | code::FAST | code::ULTRACODE => {
            let agent = app::with(|a| conversation_agent(a)).flatten();
            with(|c| {
                let o = options_of(c, agent.as_deref());
                let t = &mut c.turn;
                match n {
                    code::MODE => {
                        let list = modes(agent.as_deref().unwrap_or(&c.agent));
                        let at = list.iter().position(|(id, _)| *id == t.mode).unwrap_or(0);
                        t.mode = list[(at + 1) % list.len()].0.to_string();
                        t.fit(&o);
                    }
                    code::MODEL => t.next_model(&o),
                    code::EFFORT => t.next_effort(&o),
                    code::FAST => t.fast = !t.fast && t.fast_offered(&o),
                    _ => t.ultracode = !t.ultracode && t.ultracode_offered(&o),
                }
            });
        }
        code::AGENT => {
            let agent = with(|c| {
                c.agent = if c.agent == "claude" { "codex".into() } else { "claude".into() };
                // Models and modes differ per agent; start the new one on its defaults.
                c.turn = Turn::default();
                c.images.clear();
                c.agent.clone()
            });
            if let Some(a) = agent {
                super::settings::set("composeAgent", &a);
            }
        }
        code::FOLDER => {
            with(|c| c.picking = true);
            let picked = super::folder::pick(panel::hwnd());
            with(|c| c.picking = false);
            if let Some(dir) = picked {
                super::settings::set("composeFolder", &dir);
                with(|c| c.cwd = dir);
            }
        }
        code::HANDOFF => {
            if let Some(id) = id {
                let reply = super::call_now(&json!({"op": "chatHandoff", "id": id, "target": "terminal"}));
                match reply["error"].as_str() {
                    Some(e) => {
                        with(|c| c.error = Some(e.to_string()));
                    }
                    None => super::handoff::process(),
                }
                super::poll_chats();
            }
        }
        code::HANDOFF_CANCEL => {
            if let Some(id) = id {
                super::call(json!({"op": "chatHandoffCancel", "id": id}), tag::CHATS);
            }
        }
        code::IMPLEMENT | code::REVISE | code::REJECT => {
            let action = match n {
                code::IMPLEMENT => "implement",
                code::REVISE => "revise",
                _ => "reject",
            };
            // Revise sends what's in the message box as the feedback.
            let composer = panel::field(Field::Composer);
            let feedback = if n == code::REVISE { super::fields::text(composer).trim().to_string() } else { String::new() };
            if n == code::REVISE && feedback.is_empty() {
                with(|c| c.error = Some("Write what to change in the message box, then choose Revise.".into()));
                return;
            }
            let version = with(|c| ready_plan(&c.plans)).flatten();
            if let (Some(id), Some(version)) = (id, version) {
                if n == code::REVISE {
                    super::fields::set_text(composer, "");
                }
                with(|c| (c.error, c.core_error) = (None, None));
                call(json!({"op": "chatPlan", "id": id, "version": version, "action": action, "feedback": feedback}), tag::DONE);
            }
        }
        // Claude's slash commands, as its CLI last listed them for this folder; a choice starts the message.
        code::COMMANDS => {
            let (agent, cwd) = app::with(|a| {
                let chat = with(|c| c.id).flatten().and_then(|id| a.chats.iter().find(|c| c.id == id).map(|c| (c.agent.clone(), c.cwd.clone())));
                chat.or_else(|| with(|c| (c.agent.clone(), c.cwd.clone())))
            })
            .flatten()
            .unwrap_or_default();
            let reply = super::call_now(&json!({"op": "chatCommands", "agent": agent, "cwd": cwd}));
            let names: Vec<String> = reply["ok"]["commands"].as_array().into_iter().flatten().filter_map(Value::as_str).take(40).map(|c| format!("/{c}")).collect();
            if names.is_empty() {
                with(|c| c.error = Some("No slash commands yet. Claude lists them after its first turn in a folder.".into()));
                return;
            }
            let items: Vec<super::tray::Item> = names.iter().enumerate().map(|(n, c)| (n as u32 + 1, c.as_str(), false)).collect();
            let chosen = super::tray::menu(panel::hwnd(), &items) as usize;
            if let Some(command) = chosen.checked_sub(1).and_then(|n| names.get(n)) {
                let field = panel::field(Field::Composer);
                let rest = super::fields::text(field);
                super::fields::set_text(field, &format!("{command} {}", rest.trim_start()));
                unsafe {
                    windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(field);
                    // The caret goes after the text, ready for the command's arguments.
                    let end = windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextLengthW(field);
                    windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW(field, windows_sys::Win32::UI::Controls::EM_SETSEL, end as usize, end as isize);
                }
            }
        }
        code::IMAGE => {
            // While the Open dialog has focus the panel stays open, as for the folder picker.
            with(|c| c.picking = true);
            let bytes = choose_image();
            with(|c| c.picking = false);
            if let Some(bytes) = bytes {
                attach(&bytes);
            }
        }
        code::IMAGES_CLEAR => {
            with(|c| c.images.clear());
        }
        q if (code::STEER..code::UNQUEUE + 10).contains(&q) => {
            let (op, n) = if q >= code::UNQUEUE { ("chatQueueRemove", q - code::UNQUEUE) } else { ("chatQueueSend", q - code::STEER) };
            let message = with(|c| c.queued.get(n as usize).and_then(|m| m["id"].as_u64())).flatten();
            if let (Some(id), Some(message)) = (id, message) {
                call(json!({"op": op, "id": id, "messageId": message}), tag::DONE);
            }
        }
        code::SUBMIT | code::SKIP => {
            // Skip declines the question; the agent carries on without an answer.
            let answers = with(|c| {
                let set = c.question.take()?;
                let out = if n == code::SKIP { Value::Null } else if ask::ready(&set, &c.picks) { ask::answers(&set, &c.picks) } else {
                    c.question = Some(set);
                    return None;
                };
                c.picks.clear();
                Some(out)
            })
            .flatten();
            if let (Some(id), Some(answers)) = (id, answers) {
                let mut req = json!({"op": "chatAnswer", "id": id});
                if !answers.is_null() {
                    req["answers"] = answers;
                }
                call(req, tag::DONE);
            }
        }
        p if p >= code::PICK => {
            let (q, o) = (((p - code::PICK) / 16) as usize, ((p - code::PICK) % 16) as usize);
            let answer = with(|c| {
                let set = c.question.clone()?;
                let answer = ask::pick(&set, &mut c.picks, q, o)?;
                c.question = None;
                c.picks.clear();
                Some(answer)
            })
            .flatten();
            if let (Some(id), Some(answers)) = (id, answer) {
                call(json!({"op": "chatAnswer", "id": id, "answers": answers}), tag::DONE);
            }
        }
        _ => {}
    }
}

/// The version of the chat's latest plan when it waits for a decision; earlier plans can't be decided.
fn ready_plan(plans: &[Value]) -> Option<u64> {
    let latest = plans.iter().rev().find(|p| p["status"] != "unavailable")?;
    (latest["status"] == "ready").then(|| latest["version"].as_u64()).flatten()
}

/// The open chat's agent, if it has started.
fn conversation_agent(a: &App) -> Option<String> {
    let id = with(|c| c.id).flatten()?;
    a.chats.iter().find(|c| c.id == id).map(|c| c.agent.clone())
}

/// The question card: one single-choice question lists its options to click; more questions, or a
/// multi-select one, flow their options as chips to pick, then Submit. Skip declines. With `measure`, only
/// returns the height it takes.
fn question_card(f: &mut Frame, set: &Value, picks: &Picks, left: i32, right: i32, h: i32, measure: bool) -> i32 {
    let start = f.y;
    let immediate = ask::immediate(set);
    let gap = f.px(6.0);
    let line = f.px(22.0);
    let mut y = 0;
    for (q, item) in set["questions"].as_array().into_iter().flatten().take(4).enumerate() {
        if !measure {
            f.y = start + y;
            f.para(left, right, item["question"].as_str().unwrap_or_default(), Font::Strong, color::INK, 1);
        }
        y += line;
        let options = item["options"].as_array().into_iter().flatten().take(if immediate { 9 } else { 15 });
        if immediate {
            for (n, o) in options.enumerate() {
                let label = o["label"].as_str().unwrap_or_default();
                if !measure {
                    let look = Look::Plain { label: format!("{}   {label}", n + 1), font: Font::Body, color: color::INK, fill: Some(color::LIFT_BLOCK), left: true };
                    f.button(RECT { left, top: start + y, right, bottom: start + y + h }, look, Act::Custom(code::PICK + n as u32), format!("Option {}: {label}", n + 1));
                }
                y += h + f.px(4.0);
            }
            continue;
        }
        let chosen = picks.get(&q).cloned().unwrap_or_default();
        let mut x = left;
        for (n, o) in options.enumerate() {
            let label = o["label"].as_str().unwrap_or_default();
            let w = f.measure(label, Font::Strong) + f.px(20.0);
            if x > left && x + w > right {
                x = left;
                y += h + gap;
            }
            if !measure {
                f.chip(x, start + y, h, label, Act::Custom(code::PICK + (q * 16 + n) as u32), chosen.contains(&n));
            }
            x += w + gap;
        }
        y += h + f.px(10.0);
    }
    if !measure {
        let mut x = left;
        if !immediate {
            x += f.chip(x, start + y, h, "Submit", Act::Custom(code::SUBMIT), ask::ready(set, picks)) + f.px(8.0);
        }
        f.chip(x, start + y, h, "Skip", Act::Custom(code::SKIP), false);
        f.y = start + y + h + f.px(8.0);
    }
    y + h + f.px(8.0)
}

pub fn layout(app: &App, f: &mut Frame) {
    let snapshot = with(|c| (c.id, c.status.clone(), c.error.clone(), c.approval.clone(), c.question.clone(), c.agent.clone(), c.cwd.clone(), c.confirm_delete, ready_plan(&c.plans)));
    let Some((id, status, error, approval, question, agent, cwd, confirm_delete, plan)) = snapshot else { return };
    let (disconnected, signed_out) = with(|c| (c.disconnected, c.entries.last().is_some_and(|e| e.status == "signedOut"))).unwrap_or_default();
    // Only Claude chats decide plans here; a plan from another agent continues in its own session.
    // A chat handed to a terminal decides its plans there.
    let plan = plan.filter(|_| status != "running" && app.chats.iter().any(|c| Some(c.id) == id && c.agent == "claude" && c.handoff.is_none()));
    let pad = f.px(12.0);
    let (left, right) = (pad, f.width - pad);
    let h = f.px(28.0);
    let top = f.px(10.0);
    f.button(RECT { left, top, right: left + h, bottom: top + h }, Look::Icon('\u{E72B}'), Act::Back, "Back");
    let title = match (&app.screen, id) {
        (Screen::Compose, None) => "New chat".to_string(),
        _ => app.chats.iter().find(|c| Some(c.id) == id).map(|c| c.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Conversation".into()),
    };
    let running = status == "running";
    let mut title_right = right;
    if running {
        let x = right - f.measure("Stop", Font::Strong) - f.px(20.0);
        let w = f.chip(x, top, h, "Stop", Act::Custom(code::STOP), false);
        title_right -= w + f.px(8.0);
    } else if id.is_some() && matches!(app.screen, Screen::Chat(Conversation::Saved(_))) {
        let label = if confirm_delete { "Delete for good" } else { "Delete" };
        let x = right - f.measure(label, Font::Strong) - f.px(20.0);
        let w = f.chip(x, top, h, label, Act::Custom(code::DELETE), confirm_delete);
        title_right -= w + f.px(8.0);
    }
    let chat = app.chats.iter().find(|c| Some(c.id) == id);
    let handoff = chat.and_then(|c| c.handoff.as_ref()).and_then(|h| h["status"].as_str()).map(str::to_string);
    let error = error.or_else(|| chat.and_then(|c| c.handoff_error.clone()));
    // A chat with a session of its own can continue in a terminal; a queued handoff can be cancelled.
    match handoff.as_deref() {
        Some("queued") => {
            let x = title_right - f.measure("Cancel opening", Font::Strong) - f.px(20.0);
            let w = f.chip(x, top, h, "Cancel opening", Act::Custom(code::HANDOFF_CANCEL), false);
            title_right -= w + f.px(8.0);
        }
        // Offered while a turn runs too: the handoff then waits for the turn, as on macOS. Once a chat
        // has opened in a terminal it can be continued there again.
        state @ (Some("opened") | None) if chat.is_some_and(|c| c.session_id.is_some()) && matches!(app.screen, Screen::Chat(Conversation::Saved(_))) => {
            let label = if state.is_some() { "Continue in Terminal" } else { "Open in Terminal" };
            let x = title_right - f.measure(label, Font::Strong) - f.px(20.0);
            let w = f.chip(x, top, h, label, Act::Custom(code::HANDOFF), false);
            title_right -= w + f.px(8.0);
        }
        _ => {}
    }
    f.text(RECT { left: left + h + f.px(8.0), top, right: title_right, bottom: top + h }, title, Font::Strong, color::INK, DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
    f.y = top + h + f.px(8.0);

    // Everything below the transcript, measured first so the transcript takes the rest.
    // The next turn's choices sit above the message box; a click on one moves to its next value.
    let turn_agent = conversation_agent(app).unwrap_or_else(|| agent.clone());
    let (turn, o) = with(|c| (c.turn.clone(), options_of(c, Some(&turn_agent)))).unwrap_or_default();
    let mode_name = modes(&turn_agent).iter().find(|(id, _)| *id == turn.mode).map_or("Default", |(_, n)| n).to_string();
    let mut chips = vec![(mode_name, code::MODE, false), (turn.model_label(&o), code::MODEL, false)];
    if !turn.efforts(&o).is_empty() {
        chips.push((effort_label(&turn.effort), code::EFFORT, false));
    }
    if turn.fast_offered(&o) {
        chips.push(("Fast".into(), code::FAST, turn.fast));
    }
    if turn.ultracode_offered(&o) {
        chips.push(("Ultracode".into(), code::ULTRACODE, turn.ultracode));
    }
    if turn_agent == "claude" {
        chips.push(("/".into(), code::COMMANDS, false));
        let images = with(|c| c.images.len()).unwrap_or(0);
        chips.push(match images {
            0 => ("Image\u{2026}".into(), code::IMAGE, false),
            1 => ("1 image \u{d7}".into(), code::IMAGES_CLEAR, true),
            n => (format!("{n} images \u{d7}"), code::IMAGES_CLEAR, true),
        });
    }
    // The chips wrap onto as many rows as the panel's width needs.
    let chip_rows = {
        let (mut x, mut rows) = (left, 1);
        for (label, _, _) in &chips {
            let w = f.measure(label, Font::Strong) + f.px(20.0);
            if x > left && x + w > right {
                x = left;
                rows += 1;
            }
            x += w + f.px(8.0);
        }
        rows
    };
    let mut below = h + f.px(20.0) + (h + f.px(8.0)) * chip_rows;
    let composing = app.screen == Screen::Compose && id.is_none();
    if composing {
        below += h + f.px(8.0);
    }
    if error.is_some() {
        below += f.px(22.0);
    }
    let handoff_open = handoff.is_some();
    // A banner over the composer says why the chat can't go on, with the one thing that helps.
    let banner = if disconnected {
        Some(("Lost connection to this session", "It may have ended when Agent Island restarted. Your earlier messages stay above.", "Back to sessions", Act::Back))
    } else if status == "failed" && !handoff_open {
        Some(("This session stopped unexpectedly", "Your last message may not have been received.", "Try again", Act::Custom(code::RETRY)))
    } else if signed_out && !running && !handoff_open {
        Some(("Signed out", "Sign in through the browser, and the turn that failed is sent again.", "Sign in", Act::Custom(code::SIGN_IN)))
    } else {
        None
    };
    if banner.is_some() {
        below += f.line(Font::Strong) + f.line(Font::Small) + f.px(4.0) + h + f.px(8.0);
    }
    let (queued, queue_paused, can_steer) = with(|c| (c.queued.clone(), c.queue_paused, c.can_steer)).unwrap_or_default();
    let queued: Vec<Value> = queued.into_iter().take(3).collect();
    if !queued.is_empty() {
        below += f.px(22.0) + (h + f.px(4.0)) * queued.len() as i32 + f.px(4.0);
    }
    if plan.is_some() {
        below += f.line(Font::Strong) + f.px(4.0) + h + f.px(8.0);
    }
    if approval.is_some() {
        below += f.line(Font::Strong) + f.line(Font::Mono) + f.px(4.0) + h + f.px(8.0);
    }
    let picks = with(|c| c.picks.clone()).unwrap_or_default();
    let card = question.as_ref().map(|set| question_card(f, set, &picks, left, right, h, true)).unwrap_or(0);
    below += card;
    let height = f.limit;
    let transcript_bottom = (height - below).max(f.y + f.px(80.0));
    f.field(Field::Transcript, RECT { left, top: f.y, right, bottom: transcript_bottom });
    f.y = transcript_bottom + f.px(8.0);

    if let Some(a) = &approval {
        let tool = a["tool"].as_str().unwrap_or("A tool");
        f.para(left, right, &format!("{tool} needs your approval"), Font::Strong, color::AMBER, 1);
        f.para(left, right, a["detail"].as_str().unwrap_or_default(), Font::Mono, color::SECONDARY, 1);
        f.y += f.px(4.0);
        let w = f.chip(left, f.y, h, "Deny", Act::Custom(code::DENY), false);
        f.chip(left + w + f.px(8.0), f.y, h, "Allow", Act::Custom(code::ALLOW), true);
        f.y += h + f.px(8.0);
    }
    if let Some(set) = &question {
        question_card(f, set, &picks, left, right, h, false);
    }
    if let Some(version) = plan {
        f.para(left, right, &format!("Plan v{version} is ready for review"), Font::Strong, color::AMBER, 1);
        f.y += f.px(4.0);
        let w = f.chip(left, f.y, h, "Reject", Act::Custom(code::REJECT), false);
        let x = left + w + f.px(8.0);
        let w = f.chip(x, f.y, h, "Revise with message", Act::Custom(code::REVISE), false);
        f.chip(x + w + f.px(8.0), f.y, h, "Implement", Act::Custom(code::IMPLEMENT), true);
        f.y += h + f.px(8.0);
    }
    if let Some((title, detail, label, act)) = banner {
        f.para(left, right, title, Font::Strong, color::AMBER, 1);
        f.para(left, right, detail, Font::Small, color::SECONDARY, 1);
        f.y += f.px(4.0);
        f.chip(left, f.y, h, label, act, false);
        f.y += h + f.px(8.0);
    }
    if let Some(e) = &error {
        f.para(left, right, e, Font::Small, color::REMOVED, 1);
    }
    if composing {
        let name = if agent == "codex" { "Codex" } else { "Claude Code" };
        let w = f.chip(left, f.y, h, name, Act::Custom(code::AGENT), false);
        let folder = crate::model::tilde(&cwd, &home());
        f.chip(left + w + f.px(8.0), f.y, h, &folder, Act::Custom(code::FOLDER), false);
        f.y += h + f.px(8.0);
    }
    // Messages sent during the turn wait here; Send now hands one to the running turn when it can take it.
    if !queued.is_empty() {
        let title = if running && !queue_paused { "Queued messages" } else { "Queued messages paused" };
        f.para(left, right, title, Font::Small, color::MUTED, 1);
        for (n, m) in queued.iter().enumerate() {
            let sending = m["sending"] == true;
            let remove_w = f.measure("\u{d7}", Font::Strong) + f.px(20.0);
            let send_label = if sending { "Sending\u{2026}" } else { "Send now" };
            let send_w = f.measure(send_label, Font::Strong) + f.px(20.0);
            let x = right - remove_w;
            f.chip(x, f.y, h, "\u{d7}", Act::Custom(code::UNQUEUE + n as u32), false);
            if !sending && (!running || can_steer) {
                f.chip(x - send_w - f.px(6.0), f.y, h, send_label, Act::Custom(code::STEER + n as u32), false);
            } else {
                f.text(RECT { left: x - send_w - f.px(6.0), top: f.y, right: x - f.px(6.0), bottom: f.y + h }, send_label, Font::Small, color::MUTED, DT_VCENTER | DT_SINGLELINE | DT_CENTER);
            }
            let images = m["imageCount"].as_u64().unwrap_or(0);
            let preview = m["preview"].as_str().unwrap_or_default().replace('\n', " ");
            let preview = if images > 0 { format!("{preview}  ({images} image{})", if images == 1 { "" } else { "s" }) } else { preview };
            f.text(RECT { left, top: f.y, right: x - send_w - f.px(12.0), bottom: f.y + h }, preview, Font::Body, color::SECONDARY, DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
            f.y += h + f.px(4.0);
        }
        f.y += f.px(4.0);
    }
    // A chat continued in a terminal takes its messages there, as on macOS.
    if handoff.as_deref() == Some("opened") {
        f.para(left, right, "Continued in Terminal. Use Continue in Terminal to open it again.", Font::Small, color::SECONDARY, 2);
        f.y = f.y.max(height);
        return;
    }
    let (mut x, gap) = (left, f.px(8.0));
    for (label, n, on) in chips {
        let w = f.measure(&label, Font::Strong) + f.px(20.0);
        if x > left && x + w > right {
            x = left;
            f.y += h + gap;
        }
        x += f.chip(x, f.y, h, &label, Act::Custom(n), on) + gap;
    }
    f.y += h + gap;
    let send_w = f.measure("Send", Font::Strong) + f.px(20.0);
    f.field(Field::Composer, RECT { left, top: f.y, right: right - send_w - f.px(8.0), bottom: f.y + h + f.px(4.0) });
    f.chip(right - send_w, f.y + f.px(2.0), h, "Send", Act::Custom(code::SEND), true);
    f.y += h + f.px(16.0);
    f.y = f.y.max(height);
}

/// Add an image to the next message, or say why it can't be one.
fn attach(bytes: &[u8]) {
    match crate::image::attach(bytes) {
        Ok(image) => with(|c| {
            c.images.push(image);
            c.error = None;
        }),
        Err(e) => with(|c| c.error = Some(e.into())),
    };
}

/// The bytes of an image file chosen in the system's Open dialog.
fn choose_image() -> Option<Vec<u8>> {
    use windows_sys::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OPENFILENAMEW};
    let filter: Vec<u16> = "Images\0*.png;*.jpg;*.jpeg;*.gif;*.webp\0\0".encode_utf16().collect();
    let mut path = [0u16; 1024];
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: panel::hwnd(),
        lpstrFilter: filter.as_ptr(),
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR,
        ..unsafe { std::mem::zeroed() }
    };
    if unsafe { GetOpenFileNameW(&mut ofn) } == 0 {
        return None;
    }
    std::fs::read(super::util::from_wide(&path)).ok()
}

/// Ctrl+V in the composer with an image on the clipboard (as PNG, which screenshots and browsers put
/// there) attaches it; text pastes as usual.
pub fn paste_image() -> bool {
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW};
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    let in_composer = unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus() } == panel::field(Field::Composer);
    let claude = app::with(|a| conversation_agent(a)).flatten().or_else(|| with(|c| c.agent.clone())).is_some_and(|a| a == "claude");
    if !in_composer || !claude {
        return false;
    }
    let png = unsafe { RegisterClipboardFormatW(super::util::wide("PNG").as_ptr()) };
    // Text next to the image (cells copied from a spreadsheet, say) pastes as text.
    let text = unsafe { IsClipboardFormatAvailable(windows_sys::Win32::System::Ole::CF_UNICODETEXT as u32) } != 0;
    if text || png == 0 || unsafe { IsClipboardFormatAvailable(png) } == 0 || unsafe { OpenClipboard(panel::hwnd()) } == 0 {
        return false;
    }
    let bytes = unsafe {
        let mem = GetClipboardData(png);
        let p = if mem.is_null() { std::ptr::null_mut() } else { GlobalLock(mem) };
        let bytes = (!p.is_null()).then(|| std::slice::from_raw_parts(p.cast::<u8>(), GlobalSize(mem)).to_vec());
        if !p.is_null() {
            GlobalUnlock(mem);
        }
        CloseClipboard();
        bytes
    };
    let Some(bytes) = bytes else { return false };
    attach(&bytes);
    panel::relayout();
    true
}
