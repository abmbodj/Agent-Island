//! The conversation screen: an island chat or a session's history in a read-only RichEdit, the held
//! approval or question of the turn, and the composer. The transcript is pulled by revision on a timer
//! while the screen is open; replies come back to the host as `WM_REPLY` and land in `reply`.
use super::app::{self, App, Conversation, Screen};
use super::panel::{self, Act, Field, Frame, Look};
use super::util::{Font, color};
use crate::ask::{self, Picks};
use crate::rtf::{self, Entry, View};
use crate::turn::{self as turns, AgentOptions, Turn, effort_label};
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
    pub const FAST: u32 = 16;
    pub const RETRY: u32 = 17;
    pub const SIGN_IN: u32 = 18;
    pub const SUBMIT: u32 = 19;
    pub const SKIP: u32 = 20;
    pub const ULTRACODE: u32 = 22;
    pub const IMAGE: u32 = 23;
    pub const IMAGES_CLEAR: u32 = 24;
    /// The new-chat tab's agent toggle: pick Claude, or Codex.
    pub const AGENT_CLAUDE: u32 = 25;
    pub const AGENT_CODEX: u32 = 26;
    /// The open tray's refresh, and the Model tray's "Older models" fold.
    pub const REFRESH: u32 = 27;
    pub const OLDER: u32 = 28;
    /// The delete confirmation's Cancel.
    pub const KEEP: u32 = 29;
    /// Rows of the trays: mode `n`, model `n` (0 is Default), effort `n` (0 is Default), command `n`.
    pub const MODE_PICK: u32 = 1000;
    pub const MODEL_PICK: u32 = 1100;
    pub const EFFORT_PICK: u32 = 1200;
    pub const COMMAND_PICK: u32 = 1300;
    /// Queued message `n`: send it now (`STEER + n`) or take it out (`UNQUEUE + n`).
    pub const STEER: u32 = 40;
    pub const UNQUEUE: u32 = 50;
    /// Option `o` of question `q` is `PICK + q * 16 + o`.
    pub const PICK: u32 = 100;
}

/// The composer's open tray (`ComposerPicker`), in the card above the message field.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Picker {
    Mode,
    Model,
}

#[derive(Default)]
struct Convo {
    /// The open Mode or Model tray.
    picker: Option<Picker>,
    /// The Model tray shows its older models.
    show_older: bool,
    /// When the menus last arrived, to keep the tray's "checked … ago" counting.
    options_got: i64,
    /// Claude's slash commands for the folder, as last read; the command row the keyboard is on.
    commands: Vec<String>,
    slash_selection: usize,
    /// Esc closed the command tray; it opens again once the draft stops being a bare command.
    slash_dismissed: bool,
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
                c.options_got = super::util::now_ms();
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
    // The transcript's formatting width, so a code block's Copy can sit at its right edge.
    let field = panel::field(Field::Transcript);
    if !field.is_null() {
        let mut r: RECT = unsafe { std::mem::zeroed() };
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW(field, 0x00B2 /* EM_GETRECT */, 0, &mut r as *mut RECT as isize) };
        let dpi = unsafe { windows_sys::Win32::UI::HiDpi::GetDpiForWindow(field) }.max(96) as i32;
        rtf::set_width(((r.right - r.left) * 1440 / dpi - 60).max(0));
    }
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

thread_local! {
    /// Whether the message field is empty; layout can't read the field itself while the panel is borrowed.
    static BLANK: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// The draft after a leading `/` while it is still one word: the command tray's filter.
    static SLASH: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The command tray's filter, from a draft: `/` and a word with no space yet.
fn slash_query(text: &str) -> Option<String> {
    text.strip_prefix('/').filter(|rest| !rest.chars().any(char::is_whitespace)).map(str::to_string)
}

/// The send button dims while the message is empty, as on macOS: relayout when that flips.
pub fn edited(text: &str) {
    let blank = text.trim().is_empty();
    let mut changed = BLANK.with(|b| b.replace(blank)) != blank;
    let query = slash_query(text);
    let was = SLASH.with(|s| s.replace(query.clone()));
    if was != query {
        changed = true;
        with(|c| {
            c.slash_selection = 0;
            if query.is_none() {
                c.slash_dismissed = false;
            } else {
                // Typing `/` takes the tray slot.
                c.picker = None;
            }
        });
        if was.is_none() && query.is_some() {
            load_commands();
        }
    }
    if changed {
        panel::relayout();
    }
}

/// The open chat's agent and folder, or the composer's.
fn agent_and_folder() -> (String, String) {
    app::with(|a| {
        let chat = with(|c| c.id).flatten().and_then(|id| a.chats.iter().find(|c| c.id == id).map(|c| (c.agent.clone(), c.cwd.clone())));
        chat.or_else(|| with(|c| (c.agent.clone(), c.cwd.clone())))
    })
    .flatten()
    .unwrap_or_default()
}

/// Claude's slash commands, as its CLI last listed them for this folder.
fn load_commands() {
    let (agent, cwd) = agent_and_folder();
    if agent != "claude" {
        return;
    }
    let reply = super::call_now(&json!({"op": "chatCommands", "agent": agent, "cwd": cwd}));
    let names: Vec<String> = reply["ok"]["commands"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
    with(|c| c.commands = names);
}

/// The commands the tray shows: an exact name first, so Enter sends it, then names that start with the
/// typed text, then the rest that contain it.
fn slash_rows(c: &Convo, q: &str) -> Vec<String> {
    let q = q.to_lowercase();
    let rank = |n: &str| {
        let n = n.to_lowercase();
        if n == q { 0 } else if n.starts_with(&q) { 1 } else { 2 }
    };
    let mut hits: Vec<&String> = c.commands.iter().filter(|n| q.is_empty() || n.to_lowercase().contains(&q)).collect();
    hits.sort_by_key(|n| rank(n));
    hits.into_iter().cloned().collect()
}

/// The open command tray's filter: a Claude draft that is a bare `/word`, while no picker is open.
fn slash_open(c: &Convo) -> Option<String> {
    if c.picker.is_some() || c.slash_dismissed {
        return None;
    }
    SLASH.with(|s| s.borrow().clone())
}

const SHOWN_COMMANDS: usize = 5;

/// Put `text` in the composer with the caret at its end.
fn set_draft(text: &str) {
    let field = panel::field(Field::Composer);
    super::fields::set_text(field, text);
    unsafe {
        windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(field);
        let end = windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextLengthW(field);
        windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW(field, windows_sys::Win32::UI::Controls::EM_SETSEL, end as usize, end as isize);
    }
    edited(text);
}

/// Keys an open tray takes before the composer: Esc closes it; in the command tray Up and Down move,
/// and Tab or Enter completes the chosen command (Enter sends once the draft already is that command).
pub fn tray_key(vk: u32) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_ESCAPE, VK_RETURN, VK_TAB, VK_UP};
    let composer = panel::field(Field::Composer);
    let in_composer = unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus() } == composer;
    if vk == VK_ESCAPE as u32 {
        let closed = with(|c| {
            if c.picker.take().is_some() {
                return true;
            }
            if slash_open(c).is_some() {
                c.slash_dismissed = true;
                return true;
            }
            false
        })
        .unwrap_or(false);
        if closed {
            panel::relayout();
        }
        return closed;
    }
    if !in_composer || !(vk == VK_UP as u32 || vk == VK_DOWN as u32 || vk == VK_TAB as u32 || vk == VK_RETURN as u32) {
        return false;
    }
    let draft = super::fields::text(composer);
    if turn_agent() != "claude" {
        return false;
    }
    let pick = with(|c| {
        let q = slash_open(c)?;
        let rows = slash_rows(c, &q);
        let shown = rows.len().min(SHOWN_COMMANDS);
        if shown == 0 {
            return None;
        }
        let at = c.slash_selection.min(shown - 1);
        if vk == VK_UP as u32 {
            c.slash_selection = at.saturating_sub(1);
            return Some(None);
        }
        if vk == VK_DOWN as u32 {
            c.slash_selection = (at + 1).min(shown - 1);
            return Some(None);
        }
        let chosen = rows[at].clone();
        if vk == VK_RETURN as u32 && draft == format!("/{chosen}") {
            return None;
        }
        Some(Some(chosen))
    })
    .flatten();
    match pick {
        None => false,
        Some(None) => {
            panel::relayout();
            true
        }
        Some(Some(name)) => {
            set_draft(&format!("/{name} "));
            true
        }
    }
}

/// The agent whose menus the composer shows: the open chat's, or the new chat's. Not from inside `with`.
fn turn_agent() -> String {
    app::with(|a| conversation_agent(a)).flatten().unwrap_or_else(|| with(|c| c.agent.clone()).unwrap_or_default())
}

/// The new-chat screen with no conversation yet: it keeps the list's width, as on macOS.
pub fn composing_new() -> bool {
    with(|c| c.id.is_none()).unwrap_or(true)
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
        with(|c| c.picker = None);
        super::fields::set_text(panel::field(Field::Composer), "");
        edited("");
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
    // The tab's two segments: picking the agent already chosen does nothing.
    let n = match n {
        code::AGENT_CLAUDE | code::AGENT_CODEX => {
            let want = if n == code::AGENT_CODEX { "codex" } else { "claude" };
            if with(|c| c.agent == want).unwrap_or(true) {
                return;
            }
            code::AGENT
        }
        n => n,
    };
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
        // A chip opens its tray, or closes it; opening checks for a newer CLI or list.
        code::MODE | code::MODEL => {
            let want = if n == code::MODE { Picker::Mode } else { Picker::Model };
            let opening = with(|c| {
                let opening = c.picker != Some(want);
                c.picker = opening.then_some(want);
                opening
            })
            .unwrap_or(false);
            if opening {
                call(json!({"op": "chatOptions", "refresh": true}), tag::OPTIONS);
            }
        }
        code::KEEP => {
            with(|c| c.confirm_delete = false);
        }
        code::REFRESH => {
            with(|c| c.options_at = super::util::now_ms());
            call(json!({"op": "chatOptions", "refresh": true, "force": true}), tag::OPTIONS);
        }
        code::OLDER => {
            with(|c| c.show_older = !c.show_older);
        }
        code::FAST | code::ULTRACODE => {
            let agent = turn_agent();
            with(|c| {
                let o = options_of(c, Some(&agent));
                let t = &mut c.turn;
                if n == code::FAST {
                    t.fast = !t.fast && t.fast_offered(&o);
                } else {
                    t.ultracode = !t.ultracode && t.ultracode_offered(&o);
                }
            });
        }
        p if (code::MODE_PICK..code::COMMAND_PICK + 100).contains(&p) => {
            let agent = turn_agent();
            let command = with(|c| {
                let o = options_of(c, Some(&agent));
                match p {
                    p if p < code::MODEL_PICK => {
                        if let Some(m) = turns::modes(&agent, &o).get((p - code::MODE_PICK) as usize) {
                            c.turn.mode = m.id.clone();
                            c.turn.fit(&o);
                        }
                        // Picking a mode is the whole choice; the tray closes.
                        c.picker = None;
                    }
                    p if p < code::EFFORT_PICK => {
                        let n = (p - code::MODEL_PICK) as usize;
                        c.turn.model = n.checked_sub(1).and_then(|i| o.models.get(i)).map(|m| m.id.clone()).unwrap_or_default();
                        c.turn.fit(&o);
                    }
                    p if p < code::COMMAND_PICK => {
                        let n = (p - code::EFFORT_PICK) as usize;
                        c.turn.effort = n.checked_sub(1).and_then(|i| c.turn.efforts(&o).get(i).cloned()).unwrap_or_default();
                    }
                    p => {
                        let q = slash_open(c).unwrap_or_default();
                        return slash_rows(c, &q).get((p - code::COMMAND_PICK) as usize).cloned();
                    }
                }
                None
            })
            .flatten();
            if let Some(name) = command {
                set_draft(&format!("/{name} "));
            }
        }
        code::AGENT => {
            let agent = with(|c| {
                c.agent = if c.agent == "claude" { "codex".into() } else { "claude".into() };
                // Models and modes differ per agent; start the new one on its defaults.
                c.turn = Turn::default();
                c.picker = None;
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
    let running = status == "running";
    let chat = app.chats.iter().find(|c| Some(c.id) == id);
    let handoff = chat.and_then(|c| c.handoff.as_ref()).and_then(|h| h["status"].as_str()).map(str::to_string);
    let error = error.or_else(|| chat.and_then(|c| c.handoff_error.clone()));
    let saved = matches!(app.screen, Screen::Chat(Conversation::Saved(_)));
    if let (true, Some(c)) = (confirm_delete && saved, chat) {
        // `DeleteConfirm`: the header asks, on an inset row, with Cancel and Delete.
        let row_h = f.px(40.0);
        f.fill(RECT { left, top, right, bottom: top + row_h }, color::LIFT_INSET, 10.0);
        let bh = f.px(26.0);
        let by = top + (row_h - bh) / 2;
        let dw = f.measure("Delete", Font::Strong) + f.px(20.0);
        let cw = f.measure("Cancel", Font::Body) + f.px(20.0);
        let dx = right - f.px(10.0) - dw;
        let cx = dx - f.px(8.0) - cw;
        f.button(RECT { left: dx, top: by, right: dx + dw, bottom: by + bh }, Look::Plain { label: "Delete".into(), font: Font::Strong, color: color::INK, fill: Some(super::util::lift(color::LIFT_INSET, 0.15)), left: false }, Act::Custom(code::DELETE), "Delete this chat");
        f.button(RECT { left: cx, top: by, right: cx + cw, bottom: by + bh }, Look::Plain { label: "Cancel".into(), font: Font::Body, color: color::SECONDARY, fill: None, left: false }, Act::Custom(code::KEEP), "Keep this chat");
        let (sl, sr) = (left + f.px(10.0), cx - f.px(8.0));
        let (t1, t2) = (f.line(Font::Strong), f.line(Font::Small));
        let ty = top + (row_h - t1 - t2 - f.px(1.0)) / 2;
        f.text(RECT { left: sl, top: ty, right: sr, bottom: ty + t1 }, "Delete this chat?", Font::Strong, color::INK, DT_SINGLELINE);
        let detail = if c.status == "running" { "It stops the agent and removes the conversation." } else { "It removes the conversation." };
        f.text(RECT { left: sl, top: ty + t1 + f.px(1.0), right: sr, bottom: ty + t1 + f.px(1.0) + t2 }, detail, Font::Small, color::SECONDARY, DT_SINGLELINE | DT_END_ELLIPSIS);
        f.y = top + row_h + f.px(4.0);
    } else {
        f.button(RECT { left, top, right: left + h, bottom: top + h }, Look::Icon('\u{E72B}'), Act::Back, "Back");
        // Trailing: the status, then Open in and Delete as quiet glyph buttons (`headerBar`).
        let mut x = right;
        let (iw, ih) = (f.px(28.0), f.px(26.0));
        let iy = top + (h - ih) / 2;
        if saved && chat.is_some() {
            x -= iw;
            f.button(RECT { left: x, top: iy, right: x + iw, bottom: iy + ih }, Look::Glyph { glyph: '\u{E74D}', fill: None, ink: color::SECONDARY }, Act::Custom(code::DELETE), "Delete this chat");
            match handoff.as_deref() {
                Some("queued") => {
                    let w = f.measure("Cancel opening", Font::Body) + f.px(20.0);
                    x -= w + f.px(2.0);
                    f.button(RECT { left: x, top: iy, right: x + w, bottom: iy + ih }, Look::Plain { label: "Cancel opening".into(), font: Font::Body, color: color::SECONDARY, fill: None, left: false }, Act::Custom(code::HANDOFF_CANCEL), "Cancel opening in Terminal");
                }
                // Offered while a turn runs too: the handoff then waits for the turn, as on macOS.
                Some("opened") | None if chat.is_some_and(|c| c.session_id.is_some()) && !disconnected => {
                    x -= iw;
                    f.button(RECT { left: x, top: iy, right: x + iw, bottom: iy + ih }, Look::Glyph { glyph: '\u{E8A7}', fill: None, ink: color::SECONDARY }, Act::Custom(code::HANDOFF), "Continue this conversation in Terminal");
                }
                _ => {}
            }
        }
        if !(app.screen == Screen::Compose && id.is_none()) {
            let state = if disconnected {
                "Disconnected"
            } else if id.is_none() {
                "Loading"
            } else {
                match status.as_str() {
                    "running" => "Working",
                    "failed" => "Failed",
                    _ => "Idle",
                }
            };
            let sw = f.measure(state, Font::Small);
            x -= sw + f.px(8.0);
            f.text(RECT { left: x, top, right: x + sw + 1, bottom: top + h }, state, Font::Small, color::SECONDARY, DT_VCENTER | DT_SINGLELINE);
            // The agent's mark and the title, centred in the room between Back and the status.
            let title = chat.map(|c| c.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Conversation".into());
            let agent = chat.map(|c| c.agent.clone()).or_else(|| conversation_agent(app)).unwrap_or_else(|| agent.clone());
            let (room_l, room_r) = (left + h + f.px(8.0), x - f.px(8.0));
            let m = f.px(12.0);
            let tw = f.measure(&title, Font::Strong).min(room_r - room_l - m - f.px(6.0));
            let total = m + f.px(6.0) + tw;
            let tx = (room_l + room_r - total) / 2;
            let my = top + (h - m) / 2;
            f.mark(RECT { left: tx, top: my, right: tx + m, bottom: my + m }, &agent, None);
            let lx = tx + m + f.px(6.0);
            f.text(RECT { left: lx, top, right: lx + tw + 1, bottom: top + h }, title, Font::Strong, color::INK, DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
        }
        f.y = top + h + f.px(8.0);
    }

    // Everything below the transcript, measured first so the transcript takes the rest.
    let composing = app.screen == Screen::Compose && id.is_none();
    // A conversation's column is 560 wide at most and centred, as on macOS; so is its composer.
    let column = f.px(560.0);
    let (cleft, cright) = if composing || right - left <= column { (left, right) } else { let m = (left + right) / 2; (m - column / 2, m + column / 2) };
    let tools = toolbar(app, f, &agent, running);
    let card_h = composer_height(f, app, &tools, cright - cleft);
    let footer_h = super::footer::height(app, f);
    let mut below = card_h + f.px(if composing { 14.0 } else { 8.0 }) + footer_h;
    if error.is_some() {
        below += f.px(22.0);
    }
    let handoff_open = handoff.is_some();
    // A banner over the composer says why the chat can't go on, with the one thing that helps.
    let banner = if disconnected {
        Some(("Lost connection to this session", "It may have ended when Agent Island restarted. Your earlier messages stay above.", "Back to sessions", Act::Back))
    } else if status == "failed" && !handoff_open {
        Some(("This session stopped unexpectedly", "Your last message may not have been received.", "Try again", Act::Custom(code::RETRY)))
    } else {
        None
    };
    // Signed out has no banner on macOS: Sign in sits right under the transcript's error.
    let sign_in = signed_out && !running && !handoff_open && banner.is_none();
    if sign_in {
        below += f.px(22.0) + f.px(8.0);
    }
    if banner.is_some() {
        below += banner_height(f, cright - cleft);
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
    let tray_open = with(|c| c.picker.is_some() || slash_open(c).is_some()).unwrap_or(false);
    if composing && tray_open {
        // The hero folds away while a tray is open, so the tray has the room, as on macOS.
        f.y += f.px(8.0);
    } else if composing {
        // No conversation yet: the agent that will run the task, and what to do, centred over the composer.
        hero(app, f, &agent, &cwd, left, right);
    } else {
        let transcript_bottom = (height - below).max(f.y + f.px(80.0));
        f.field(Field::Transcript, RECT { left: cleft, top: f.y, right: cright, bottom: transcript_bottom });
        f.y = transcript_bottom + f.px(8.0);
    }

    if let Some(a) = &approval {
        let tool = a["tool"].as_str().unwrap_or("A tool");
        f.para(cleft, cright, &format!("{tool} needs your approval"), Font::Strong, color::AMBER, 1);
        f.para(cleft, cright, a["detail"].as_str().unwrap_or_default(), Font::Mono, color::SECONDARY, 1);
        f.y += f.px(4.0);
        let w = f.chip(cleft, f.y, h, "Deny", Act::Custom(code::DENY), false);
        f.chip(cleft + w + f.px(8.0), f.y, h, "Allow", Act::Custom(code::ALLOW), true);
        f.y += h + f.px(8.0);
    }
    if let Some(set) = &question {
        question_card(f, set, &picks, left, right, h, false);
    }
    if let Some(version) = plan {
        f.para(cleft, cright, &format!("Plan v{version} is ready for review"), Font::Strong, color::AMBER, 1);
        f.y += f.px(4.0);
        let w = f.chip(cleft, f.y, h, "Reject", Act::Custom(code::REJECT), false);
        let x = cleft + w + f.px(8.0);
        let w = f.chip(x, f.y, h, "Revise with message", Act::Custom(code::REVISE), false);
        f.chip(x + w + f.px(8.0), f.y, h, "Implement", Act::Custom(code::IMPLEMENT), true);
        f.y += h + f.px(8.0);
    }
    if sign_in {
        // `.borderedProminent` in ink, small.
        let w = f.measure("Sign in", Font::Medium) + f.px(20.0);
        f.button(RECT { left: cleft, top: f.y, right: cleft + w, bottom: f.y + f.px(22.0) }, Look::Plain { label: "Sign in".into(), font: Font::Medium, color: color::PANEL, fill: Some(color::INK), left: false }, Act::Custom(code::SIGN_IN), "Opens your browser to sign in to Claude, then resends your message");
        f.y += f.px(22.0) + f.px(8.0);
    }
    if let Some((title, detail, label, act)) = banner {
        // `Banner`: on an inset row, a triangle and the title, the detail, then the one thing that helps.
        let top = f.y;
        let bh = banner_height(f, cright - cleft) - f.px(8.0);
        f.fill(RECT { left: cleft, top, right: cright, bottom: top + bh }, color::LIFT_INSET, 10.0);
        let (l, r) = (cleft + f.px(10.0), cright - f.px(10.0));
        let mut y = top + f.px(10.0);
        let lh = f.line(Font::Strong);
        f.text(RECT { left: l, top: y, right: l + f.px(14.0), bottom: y + lh }, "\u{26A0}", Font::Small, color::SECONDARY, DT_VCENTER | DT_SINGLELINE);
        f.text(RECT { left: l + f.px(17.0), top: y, right: r, bottom: y + lh }, title, Font::Strong, color::INK, DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
        y += lh + f.px(6.0);
        let lines = banner_lines(f, detail, r - l);
        let dh = f.line(Font::Body) * lines;
        f.text(RECT { left: l, top: y, right: r, bottom: y + dh }, detail, Font::Body, color::SECONDARY, DT_WORDBREAK);
        y += dh + f.px(6.0);
        let w = f.measure(label, Font::Medium) + f.px(20.0);
        f.button(RECT { left: l, top: y, right: l + w, bottom: y + f.px(26.0) }, Look::Plain { label: label.into(), font: Font::Medium, color: color::INK, fill: Some(super::util::lift(color::LIFT_INSET, 0.11)), left: false }, act, label);
        f.y = top + bh + f.px(8.0);
    }
    if let Some(e) = &error {
        // Errors are neutral, with a triangle, as on macOS: amber stays "needs you".
        f.para(cleft + f.px(12.0), cright, &format!("\u{26A0} {e}"), Font::Small, color::SECONDARY, 1);
        f.y += f.px(4.0);
    }
    // Messages sent during the turn wait here; Send now hands one to the running turn when it can take it.
    if !queued.is_empty() {
        let title = if running && !queue_paused { "Queued messages" } else { "Queued messages paused" };
        f.para(cleft + f.px(10.0), cright, title, Font::Small, color::SECONDARY, 1);
        for (n, m) in queued.iter().enumerate() {
            let sending = m["sending"] == true;
            let remove_w = f.measure("\u{d7}", Font::Strong) + f.px(20.0);
            let send_label = if sending { "Sending\u{2026}" } else { "Send now" };
            let send_w = f.measure(send_label, Font::Strong) + f.px(20.0);
            let x = cright - f.px(10.0) - remove_w;
            f.chip(x, f.y, h, "\u{d7}", Act::Custom(code::UNQUEUE + n as u32), false);
            if !sending && (!running || can_steer) {
                f.chip(x - send_w - f.px(6.0), f.y, h, send_label, Act::Custom(code::STEER + n as u32), false);
            } else {
                f.text(RECT { left: x - send_w - f.px(6.0), top: f.y, right: x - f.px(6.0), bottom: f.y + h }, send_label, Font::Small, color::MUTED, DT_VCENTER | DT_SINGLELINE | DT_CENTER);
            }
            let images = m["imageCount"].as_u64().unwrap_or(0);
            let preview = m["preview"].as_str().unwrap_or_default().replace('\n', " ");
            let preview = if images > 0 { format!("{preview}  ({images} image{})", if images == 1 { "" } else { "s" }) } else { preview };
            f.text(RECT { left: cleft + f.px(10.0), top: f.y, right: x - send_w - f.px(12.0), bottom: f.y + h }, preview, Font::Small, color::INK, DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
            f.y += h + f.px(4.0);
        }
        f.y += f.px(4.0);
    }
    // A chat continued in a terminal takes its messages there, as on macOS.
    if handoff.as_deref() == Some("opened") {
        f.para(cleft, cright, "Continued in Terminal. Use Continue in Terminal to open it again.", Font::Small, color::SECONDARY, 2);
        f.y = f.y.max(height - footer_h);
        super::footer::layout(app, f);
        return;
    }
    if composing {
        context_tab(f, &agent, &cwd, cleft, cright);
    }
    composer_card(f, app, tools, cleft, cright);
    f.y += f.px(if composing { 14.0 } else { 8.0 });
    if !composing {
        f.y = f.y.max(height - footer_h);
    }
    super::footer::layout(app, f);
}

/// Lines a banner's detail takes at `width` (one or two).
fn banner_lines(f: &mut Frame, detail: &str, width: i32) -> i32 {
    if f.measure(detail, Font::Body) > width { 2 } else { 1 }
}

/// A banner's height with the gap under it; the longest detail decides, as only one shows.
fn banner_height(f: &mut Frame, width: i32) -> i32 {
    let inner = width - f.px(20.0);
    let lines = ["It may have ended when Agent Island restarted. Your earlier messages stay above.", "Your last message may not have been received."]
        .iter()
        .map(|d| banner_lines(f, d, inner))
        .max()
        .unwrap_or(1);
    f.px(10.0) + f.line(Font::Strong) + f.px(6.0) + f.line(Font::Body) * lines + f.px(6.0) + f.px(26.0) + f.px(10.0) + f.px(8.0)
}

/// One control in the composer's toolbar.
struct Tool {
    look: Look,
    act: Act,
    name: String,
    w: i32,
    /// Leading group (attach, mode, commands) or trailing (model, effort, send).
    lead: bool,
}

/// A quiet picker chip, as macOS's `PickerChip`: an optional glyph, its name, a detail in `secondary`, a chevron.
fn picker(f: &mut Frame, icon: Option<char>, label: &str, detail: Option<String>, chevron: bool, on: bool, tint: Option<windows_sys::Win32::Foundation::COLORREF>) -> (Look, i32) {
    let mut w = f.px(14.0) + f.measure(label, if tint.is_some() { Font::Strong } else { Font::Body });
    if icon.is_some() {
        w += f.px(17.0);
    }
    if let Some(d) = &detail {
        w += f.measure(d, Font::Body) + f.px(5.0);
    }
    if chevron {
        w += f.px(13.0);
    }
    (Look::Chip { icon, label: label.into(), detail, chevron, on, tint }, w)
}

/// The modes the tray lists: Auto only when the chosen model can run it, as on macOS.
fn mode_list(agent: &str, turn: &Turn, o: &AgentOptions) -> Vec<turns::ModeInfo> {
    let current = turn.chosen(o);
    turns::modes(agent, o).into_iter().filter(|m| m.id != "auto" || current.is_none_or(|m| m.auto)).collect()
}

/// The composer's toolbar, as macOS's: attach and the Mode chip on the leading side; the Model chip (with
/// its effort), Stop while a turn runs, and the round send button on the trailing side.
fn toolbar(app: &App, f: &mut Frame, agent: &str, running: bool) -> Vec<Tool> {
    let turn_agent = conversation_agent(app).unwrap_or_else(|| agent.to_string());
    let (turn, o, open) = with(|c| (c.turn.clone(), options_of(c, Some(&turn_agent)), c.picker)).unwrap_or_default();
    let mode = turns::mode_info(&turn.mode_id(&turn_agent));
    let icon = f.px(24.0);
    let mut tools = vec![];
    if turn_agent == "claude" {
        let images = with(|c| c.images.len()).unwrap_or(0);
        if images == 0 {
            tools.push(Tool { look: Look::Glyph { glyph: '\u{E710}', fill: None, ink: color::SECONDARY }, act: Act::Custom(code::IMAGE), name: "Attach images, or paste them".into(), w: icon, lead: true });
        } else {
            let label = if images == 1 { "1 image \u{d7}".to_string() } else { format!("{images} images \u{d7}") };
            let (look, w) = picker(f, None, &label, None, false, true, None);
            tools.push(Tool { look, act: Act::Custom(code::IMAGES_CLEAR), name: "Remove attached images".into(), w, lead: true });
        }
    }
    let (look, w) = picker(f, Some(mode.icon), &mode.name, None, true, open == Some(Picker::Mode), None);
    tools.push(Tool { look, act: Act::Custom(code::MODE), name: format!("Mode: {}. {}", mode.name, mode.detail), w, lead: true });
    let model = turn.model_label(&o);
    let effort = (!turn.effort.is_empty()).then(|| effort_label(&turn.effort));
    let glyph = if turn.ultracode { Some('\u{E734}') } else if turn.fast { Some('\u{E945}') } else { None };
    let (look, w) = picker(f, glyph, &model, effort.clone(), true, open == Some(Picker::Model), turn.ultracode.then_some(color::ULTRACODE));
    let mut name = format!("Model: {model}");
    if let Some(e) = &effort {
        name += &format!(", effort {e}");
    }
    tools.push(Tool { look, act: Act::Custom(code::MODEL), name, w, lead: false });
    if running {
        tools.push(Tool { look: Look::Glyph { glyph: '\u{E71A}', fill: None, ink: color::INK }, act: Act::Custom(code::STOP), name: "Stop this turn".into(), w: icon, lead: false });
    }
    let blank = BLANK.with(|b| b.get()) && with(|c| c.images.is_empty()).unwrap_or(true);
    let new = app.screen == Screen::Compose && with(|c| c.id.is_none()).unwrap_or(true);
    let hint = if new { format!("Describe a task for {}…", if turn_agent == "codex" { "Codex" } else { "Claude Code" }) } else if running { "Queue a follow-up…".into() } else { "Reply…".into() };
    super::fields::set_placeholder(&hint);
    let (fill, ink) = if blank { (color::LIFT_RAISED, color::MUTED) } else { (color::INK, color::PANEL) };
    let send_name = if running { "Queue for the next turn (Enter)" } else { "Send (Enter)" };
    tools.push(Tool { look: Look::Glyph { glyph: if running { '\u{E710}' } else { '\u{E74A}' }, fill: Some(fill), ink }, act: Act::Custom(code::SEND), name: send_name.into(), w: icon, lead: false });
    tools
}

/// Rows the toolbar needs in `inner` width: one, or two when the groups don't fit side by side.
fn toolbar_rows(f: &Frame, tools: &[Tool], inner: i32) -> i32 {
    let gap = f.px(4.0);
    let total: i32 = tools.iter().map(|t| t.w + gap).sum::<i32>() + f.px(6.0);
    if total <= inner { 1 } else { 2 }
}

const FIELD_H: f32 = 40.0;
const TRAY_ROW: f32 = 26.0;

/// The open tray, inside the card above the field (`PickerTray`, `CommandTray`), then its hairline. With
/// `measure`, only returns the height it takes.
fn tray(f: &mut Frame, app: &App, left: i32, right: i32, measure: bool) -> i32 {
    let agent = conversation_agent(app).unwrap_or_else(|| with(|c| c.agent.clone()).unwrap_or_default());
    let Some((picker, turn, o, show_older, got, slash, commands, selection)) = with(|c| {
        let slash = slash_open(c);
        let rows = slash.as_ref().map(|q| slash_rows(c, q)).unwrap_or_default();
        (c.picker, c.turn.clone(), options_of(c, Some(&agent)), c.show_older, c.options_got, slash, rows, c.slash_selection)
    }) else {
        return 0;
    };
    if picker.is_none() && slash.is_none() {
        return 0;
    }
    let top = f.y;
    let (l, r) = (left + f.px(4.0), right - f.px(4.0));
    let row = f.px(TRAY_ROW);
    let mut y = top + f.px(6.0);
    let line = f.line(Font::SmallStrong);
    let section = |f: &mut Frame, y: i32, title: &str| {
        if !measure {
            f.text(RECT { left: l + f.px(6.0), top: y, right: r, bottom: y + line }, title, Font::SmallStrong, color::SECONDARY, DT_VCENTER | DT_SINGLELINE);
        }
    };
    let note = |f: &mut Frame, y: i32, text: &str| {
        if !measure {
            f.text(RECT { left: l + f.px(6.0), top: y, right: r - f.px(6.0), bottom: y + row }, text, Font::Small, color::SECONDARY, DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
        }
    };
    match picker {
        Some(p) => {
            // The header: the section, where the lists came from, and Check now.
            let head = f.px(22.0);
            let name = if agent == "codex" { "Codex" } else { "Claude Code" };
            if !measure {
                f.text(RECT { left: l + f.px(6.0), top: y, right: r, bottom: y + head }, if p == Picker::Mode { "Mode" } else { "Model" }, Font::SmallStrong, color::SECONDARY, DT_VCENTER | DT_SINGLELINE);
                let cli = [Some(name.to_string()), o.version.clone()].into_iter().flatten().collect::<Vec<_>>().join(" ");
                let provenance = if o.loading {
                    format!("Checking {cli}…")
                } else {
                    let ago = o.checked.map(|s| turns::checked(s + ((super::util::now_ms() - got).max(0) / 1000) as u64));
                    [Some(cli), ago].into_iter().flatten().collect::<Vec<_>>().join(" · ")
                };
                let b = RECT { left: r - head, top: y, right: r, bottom: y + head };
                let title_w = f.measure("Model", Font::SmallStrong) + f.px(14.0);
                f.text(RECT { left: l + title_w, top: y, right: b.left - f.px(6.0), bottom: y + head }, provenance, Font::Small, color::SECONDARY, DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_PATH_ELLIPSIS);
                let look = Look::Glyph { glyph: if o.loading { '\u{E895}' } else { '\u{E72C}' }, fill: None, ink: color::SECONDARY };
                f.button(b, look, Act::Custom(code::REFRESH), format!("Ask {name} again for its models and modes"));
            }
            y += head + f.px(4.0);
            match p {
                Picker::Mode => {
                    let current = turn.mode_id(&agent);
                    for (n, m) in mode_list(&agent, &turn, &o).iter().enumerate() {
                        if !measure {
                            let look = Look::TrayRow { icon: Some(m.icon), name: m.name.clone(), detail: m.detail.clone(), selected: m.id == current, hint: false };
                            f.button(RECT { left: l, top: y, right: r, bottom: y + row }, look, Act::Custom(code::MODE_PICK + n as u32), format!("{}, {}", m.name, m.detail));
                        }
                        y += row;
                    }
                }
                Picker::Model => {
                    let mut rows: Vec<(usize, String, String, bool)> = vec![(0, "Default".into(), format!("Your {name} setting"), turn.model.is_empty())];
                    let latest = o.models.iter().enumerate().filter(|(_, m)| m.latest);
                    rows.extend(latest.map(|(i, m)| (i + 1, m.name.clone(), m.description.clone(), m.id == turn.model)));
                    let older: Vec<(usize, &turns::ModelOption)> = o.models.iter().enumerate().filter(|(_, m)| !m.latest).collect();
                    for (n, title, detail, selected) in &rows {
                        if !measure {
                            let look = Look::TrayRow { icon: None, name: title.clone(), detail: detail.clone(), selected: *selected, hint: false };
                            f.button(RECT { left: l, top: y, right: r, bottom: y + row }, look, Act::Custom(code::MODEL_PICK + *n as u32), title.clone());
                        }
                        y += row;
                    }
                    if !older.is_empty() {
                        let h = f.px(24.0);
                        if !measure {
                            let label = if show_older { "Older models".to_string() } else { format!("Older models ({})", older.len()) };
                            let look = Look::Toggle { glyph: if show_older { '\u{E70D}' } else { '\u{E76C}' }, label, shut: false };
                            let x = l + f.px(6.0);
                            let w = f.measure("Older models (99)", Font::Small) + f.px(24.0);
                            f.button(RECT { left: x, top: y, right: x + w, bottom: y + h }, look, Act::Custom(code::OLDER), if show_older { "Hide older models" } else { "Show older models" });
                        }
                        y += h;
                        // Folded, only a chosen older model stays in view, so the current pick is never hidden.
                        for (i, m) in older.iter().filter(|(_, m)| show_older || m.id == turn.model) {
                            if !measure {
                                let look = Look::TrayRow { icon: None, name: m.name.clone(), detail: m.description.clone(), selected: m.id == turn.model, hint: false };
                                f.button(RECT { left: l, top: y, right: r, bottom: y + row }, look, Act::Custom(code::MODEL_PICK + *i as u32 + 1), m.name.clone());
                            }
                            y += row;
                        }
                    }
                    if o.models.is_empty() {
                        let text = if o.loading { format!("Asking {name} for its models…") } else { o.error.clone().unwrap_or_else(|| "Models unavailable".into()) };
                        let h = f.px(28.0);
                        if !measure {
                            f.text(RECT { left: l + f.px(6.0), top: y, right: r - f.px(6.0), bottom: y + h }, text, Font::Small, color::SECONDARY, DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
                        }
                        y += h;
                    }
                    let levels = turn.efforts(&o);
                    if !levels.is_empty() {
                        y += f.px(6.0);
                        if !measure {
                            f.fill(RECT { left: l + f.px(6.0), top: y, right: r - f.px(6.0), bottom: y + f.px(1.0).max(1) }, super::util::lift(color::LIFT_BLOCK, 0.08), 0.0);
                        }
                        y += f.px(1.0).max(1) + f.px(6.0);
                        // Effort as a segmented row: Default, then each level the chosen model takes.
                        let h = f.px(26.0);
                        if !measure {
                            let x = l + f.px(6.0);
                            let lw = f.measure("Effort", Font::Body);
                            f.text(RECT { left: x, top: y, right: x + lw + 1, bottom: y + h }, "Effort", Font::Body, color::SECONDARY, DT_VCENTER | DT_SINGLELINE);
                            let track = RECT { left: x + lw + f.px(8.0), top: y, right: r - f.px(6.0), bottom: y + h };
                            let inset = super::util::lift(color::LIFT_BLOCK, 0.06);
                            f.fill(track, inset, 8.0);
                            let names: Vec<String> = std::iter::once("Default".to_string()).chain(levels.iter().map(|e| effort_label(e))).collect();
                            // Each segment fits its name (`fixedSize`), and the room left is shared out evenly.
                            let (hair, n) = (f.px(2.0), names.len() as i32);
                            let room = track.right - track.left - hair * (n + 1);
                            let needs: Vec<i32> = names.iter().map(|l| f.measure(l, Font::Medium) + f.px(12.0)).collect();
                            let total: i32 = needs.iter().sum();
                            let widths: Vec<i32> = if total <= room {
                                needs.iter().map(|w| w + (room - total) / n).collect()
                            } else {
                                needs.iter().map(|w| w * room / total).collect()
                            };
                            let mut sx = track.left + hair;
                            for (i, label) in names.iter().enumerate() {
                                let w = widths[i];
                                let on = if i == 0 { turn.effort.is_empty() } else { levels[i - 1] == turn.effort };
                                f.button(RECT { left: sx, top: y + hair, right: sx + w, bottom: y + h - hair }, Look::Pill { label: label.clone(), on }, Act::Custom(code::EFFORT_PICK + i as u32), format!("Effort: {label}"));
                                sx += w + hair;
                            }
                        }
                        y += h;
                    }
                    let fast = turn.fast_offered(&o) && agent == "claude";
                    let ultra = turn.ultracode_offered(&o) && agent == "claude";
                    if fast || ultra {
                        y += f.px(4.0);
                        let h = f.px(28.0);
                        for (on, code, icon, title, detail) in [
                            (fast, code::FAST, '\u{E945}', "Fast mode", "Quicker output, billed higher"),
                            (ultra, code::ULTRACODE, '\u{E734}', "Ultracode", "Plans and runs long multi-step work"),
                        ] {
                            if !on {
                                continue;
                            }
                            if !measure {
                                let set = if code == code::FAST { turn.fast } else { turn.ultracode };
                                f.button(RECT { left: l, top: y, right: r, bottom: y + h }, Look::Switch { icon, name: title.into(), detail: detail.into(), on: set }, Act::Custom(code), title);
                            }
                            y += h;
                        }
                    }
                }
            }
        }
        None => {
            section(f, y, "Commands");
            y += line + f.px(4.0);
            if agent == "codex" {
                note(f, y, "Start the chat, then open it in a terminal to use Codex commands.");
                y += row;
            } else {
                let all = with(|c| c.commands.is_empty()).unwrap_or(true);
                if all {
                    note(f, y, "Claude lists its commands after your first message here.");
                    y += row;
                } else if commands.is_empty() {
                    note(f, y, "No matching command");
                    y += row;
                }
                let shown = commands.len().min(SHOWN_COMMANDS);
                for (i, name) in commands.iter().take(shown).enumerate() {
                    if !measure {
                        let (plugin, command) = match name.split_once(':') {
                            Some((p, c)) => (p.to_string(), c.to_string()),
                            None => (String::new(), name.clone()),
                        };
                        let look = Look::TrayRow { icon: None, name: format!("/{command}"), detail: plugin, selected: false, hint: i == selection.min(shown - 1) };
                        f.button(RECT { left: l, top: y, right: r, bottom: y + row }, look, Act::Custom(code::COMMAND_PICK + i as u32), format!("/{name}"));
                    }
                    y += row;
                }
                if commands.len() > SHOWN_COMMANDS {
                    note(f, y, &format!("{} more, keep typing", commands.len() - SHOWN_COMMANDS));
                    y += row;
                }
            }
        }
    }
    y += f.px(4.0);
    // The hairline between the tray and the field.
    if !measure {
        f.fill(RECT { left: left + f.px(12.0), top: y, right: right - f.px(12.0), bottom: y + f.px(1.0).max(1) }, super::util::lift(color::LIFT_BLOCK, 0.08), 0.0);
    }
    y += f.px(1.0).max(1);
    y - top
}

fn composer_height(f: &mut Frame, app: &App, tools: &[Tool], width: i32) -> i32 {
    let rows = toolbar_rows(f, tools, width - f.px(12.0));
    tray(f, app, 0, width, true) + f.px(4.0) + f.px(FIELD_H) + f.px(4.0) + rows * f.px(24.0) + (rows - 1) * f.px(4.0) + f.px(6.0)
}

/// The message card (`Composer.card`): an open tray, the field, then the toolbar, all on one block-lift surface.
fn composer_card(f: &mut Frame, app: &App, tools: Vec<Tool>, left: i32, right: i32) {
    let top = f.y;
    let h = composer_height(f, app, &tools, right - left);
    f.fill(RECT { left, top, right, bottom: top + h }, color::LIFT_BLOCK, 14.0);
    let card_top = top;
    let tray_h = tray(f, app, left, right, false);
    let top = top + tray_h;
    let gutter = f.px(10.0);
    f.field(Field::Composer, RECT { left: left + gutter, top: top + f.px(6.0), right: right - gutter, bottom: top + f.px(4.0) + f.px(FIELD_H) });
    let inner_l = left + f.px(6.0);
    let inner_r = right - f.px(6.0);
    let rows = toolbar_rows(f, &tools, inner_r - inner_l);
    let row_h = f.px(24.0);
    let gap = f.px(4.0);
    let first = top + f.px(4.0) + f.px(FIELD_H) + f.px(4.0);
    let trail_y = first + (rows - 1) * (row_h + gap);
    let mut x = inner_l;
    for t in tools.iter().filter(|t| t.lead) {
        f.button(RECT { left: x, top: first, right: x + t.w, bottom: first + row_h }, t.look.clone(), t.act.clone(), t.name.clone());
        x += t.w + gap;
    }
    let trail_w: i32 = tools.iter().filter(|t| !t.lead).map(|t| t.w + gap).sum::<i32>() - gap;
    let mut x = inner_r - trail_w;
    for t in tools.iter().filter(|t| !t.lead) {
        f.button(RECT { left: x, top: trail_y, right: x + t.w, bottom: trail_y + row_h }, t.look.clone(), t.act.clone(), t.name.clone());
        x += t.w + gap;
    }
    f.y = card_top + h;
}

/// Who runs the task and where: a quieter tab tucked behind the card's top edge (`Composer.context`).
fn context_tab(f: &mut Frame, agent: &str, cwd: &str, left: i32, right: i32) {
    let top = f.y;
    let seg_h = f.px(22.0);
    let tab_h = f.px(2.0) + seg_h + f.px(2.0);
    let (tl, tr) = (left + f.px(12.0), right - f.px(12.0));
    // Runs on under the card, which covers its lower corners.
    f.fill(RECT { left: tl, top, right: tr, bottom: top + tab_h + f.px(14.0) }, color::LIFT_INSET, 12.0);
    let mut x = tl + f.px(4.0);
    let y = top + f.px(2.0);
    for (a, label, act) in [("claude", "Claude", code::AGENT_CLAUDE), ("codex", "Codex", code::AGENT_CODEX)] {
        let on = agent == a;
        let w = f.px(8.0) + f.px(11.0) + f.px(5.0) + f.measure(label, Font::Body) + f.px(8.0);
        f.button(RECT { left: x, top: y, right: x + w, bottom: y + seg_h }, Look::Segment { agent: a.into(), label: label.into(), on }, Act::Custom(act), if a == "codex" { "Codex" } else { "Claude Code" });
        x += w + f.px(2.0);
    }
    let folder = crate::model::tilde(cwd, &home());
    let name = std::path::Path::new(&folder).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(folder.clone());
    let w = (f.measure(&name, Font::Body) + f.px(16.0) + f.px(16.0)).min(tr - x - f.px(8.0));
    let fx = tr - f.px(4.0) - w;
    f.button(RECT { left: fx, top: y, right: fx + w, bottom: y + seg_h }, Look::Chip { icon: None, label: name, detail: None, chevron: false, on: false, tint: None }, Act::Custom(code::FOLDER), format!("Working folder: {folder}"));
    f.y = top + tab_h;
}

/// The agent that will run the task, and what to do (`NewChatView.hero`).
fn hero(app: &App, f: &mut Frame, agent: &str, cwd: &str, left: i32, right: i32) {
    let history = !app.snapshot.sessions.is_empty() || !app.chats.is_empty();
    f.y += f.px(8.0);
    let m = f.px(22.0);
    let mid = (left + right) / 2;
    f.mark(RECT { left: mid - m / 2, top: f.y, right: mid + m / 2, bottom: f.y + m }, agent, None);
    f.y += m + f.px(2.0) + f.px(6.0);
    let name = if agent == "codex" { "Codex" } else { "Claude Code" };
    let title = if history { format!("Hand {name} a task") } else { "No agent sessions".into() };
    let lh = f.line(Font::Title);
    f.text(RECT { left, top: f.y, right, bottom: f.y + lh }, title, Font::Title, color::INK, DT_CENTER | DT_SINGLELINE);
    f.y += lh + f.px(6.0);
    let folder = crate::model::tilde(cwd, &home());
    let dir = std::path::Path::new(&folder).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(folder);
    let sub = if history { format!("It starts in {dir}.") } else { "Type below to start one, or open Claude Code or Codex.".into() };
    let sh = f.line(Font::Small);
    f.text(RECT { left: left + f.px(16.0), top: f.y, right: right - f.px(16.0), bottom: f.y + sh }, sub, Font::Small, color::SECONDARY, DT_CENTER | DT_SINGLELINE | DT_PATH_ELLIPSIS);
    f.y += sh + f.px(16.0);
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
