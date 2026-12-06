//! What each control does, and which screen lays itself out. State changes happen inside a short borrow
//! of the app; Win32 calls that may re-enter the panel (relayout, focus, menus) happen after it.
use super::app::{self, App, Screen};
use super::panel::{self, Act, Field, Frame};
use super::util::now_ms;
use crate::lines::Route;
use crate::model::Key;
use windows_sys::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

pub fn layout(app: &App, f: &mut Frame) {
    match &app.screen {
        Screen::List => super::list::layout(app, f),
        Screen::Chat(_) | Screen::Compose => super::chat::layout(app, f),
        Screen::Setup => super::setup::layout(app, f),
    }
}

/// Run the fast timer while an answer waits out its undo window or a receipt shows.
fn pace() {
    let busy = app::with(|a| a.responder.staged.is_some() || a.responder.receipt.is_some()).unwrap_or(false);
    let h = panel::hwnd();
    unsafe {
        if busy {
            SetTimer(h, panel::TIMER_FAST, 100, None);
        } else {
            KillTimer(h, panel::TIMER_FAST);
        }
    }
}

fn answer(f: impl FnOnce(&mut App, &crate::model::Attention, i64)) {
    app::with(|a| {
        if let Some((_, item, _, _)) = super::cards::current(a) {
            let item = item.clone();
            f(a, &item, now_ms());
        }
    });
    sync_answer();
    pace();
}

/// The answer fields show the responder's text: cleared once an answer is taken, so a secret never stays
/// in a hidden field, and given back on undo.
fn sync_answer() {
    let text = app::with(|a| a.responder.free_text.clone()).unwrap_or_default();
    for field in [Field::Answer, Field::Secret] {
        super::fields::set_text(panel::field(field), &text);
    }
}

pub fn act(act: Act) {
    match act {
        Act::Route(r) => {
            app::with(|a| a.go(r));
        }
        Act::Back => {
            escape();
            return;
        }
        Act::Search => {
            app::with(|a| {
                a.go(Route::Search);
                a.results = a.list.search(&a.search);
            });
            panel::relayout();
            unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(panel::field(Field::Search)) };
            return;
        }
        Act::NewChat => {
            app::with(|a| a.screen = Screen::Compose);
            super::chat::opened();
        }
        Act::Page(d) => {
            app::with(|a| a.page = (a.page as isize + d).max(0) as usize);
        }
        Act::Open(id) => {
            app::with(|a| a.open(&id));
            super::chat::opened();
        }
        Act::Subagents(key) => {
            app::with(|a| {
                if !a.open_groups.remove(&key) {
                    a.open_groups.insert(key);
                }
            });
        }
        Act::Project(id) => {
            app::with(|a| a.expanded_project = if a.expanded_project.as_ref() == Some(&id) { None } else { Some(id) });
        }
        Act::Allow(_) => answer(|a, item, now| a.responder.allow(item, now)),
        Act::Deny(_) => answer(|a, item, now| a.responder.deny(item, now)),
        Act::AllowSession(_) => answer(|a, item, now| a.responder.allow_session(item, now)),
        Act::Pick(_, n) => answer(|a, item, now| a.responder.pick(item, n, now)),
        Act::SubmitPicks(_) => answer(|a, item, now| a.responder.submit_picks(item, now)),
        Act::SubmitText(_) => answer(|a, item, now| a.responder.submit_text(item, now)),
        Act::Undo => {
            app::with(|a| {
                let cards: Vec<crate::model::Attention> = a.snapshot.cards().into_iter().map(|(_, x)| x.clone()).collect();
                let refs: Vec<&crate::model::Attention> = cards.iter().collect();
                a.responder.undo(&refs);
            });
            sync_answer();
            pace();
        }
        Act::Card(d) => {
            app::with(|a| {
                let n = a.snapshot.cards().len();
                a.responder.step(d, n);
            });
        }
        Act::AnswerIn(key) => {
            jump(&key);
            return;
        }
        Act::ReadPlan(id) => super::chat::read_plan(id),
        Act::Usage => {
            super::footer::toggle();
            app::with(|a| a.codex_usage_at = 0);
            read_codex_usage();
        }
        Act::Custom(n) => {
            let setup = app::with(|a| a.screen == Screen::Setup).unwrap_or(false);
            if !(setup && super::setup::custom(n)) {
                super::chat::custom(n);
            }
        }
    }
    panel::relayout();
}

/// Bring the session's terminal or editor forward and get out of the way.
pub fn jump(key: &Key) {
    let session = app::with(|a| a.snapshot.session(key).cloned()).flatten();
    if let Some(s) = session {
        release(&s);
        if s.state == crate::model::State::Finished {
            app::with(|a| a.acknowledge(key));
        } else {
            super::send(&serde_json::json!({"type": "dismissNextStep", "agent": s.agent, "id": s.id}));
        }
        if super::jump::to(&s) {
            panel::hide();
        }
    }
}

/// Hand a session's held-while-away requests back to the agent's own prompt.
fn release(s: &crate::model::Session) {
    for a in s.pending.iter().filter(|a| a.held && a.releasable) {
        super::send(&serde_json::json!({"type": "release", "id": a.id}));
    }
}

/// Another window came to the front: release requests from sessions whose terminal it is, as macOS does
/// when you switch to an app. Nothing is looked up unless a request could be released.
pub fn foreground(hwnd: windows_sys::Win32::Foundation::HWND) {
    let sessions: Vec<crate::model::Session> = app::with(|a| a.snapshot.sessions.iter().filter(|s| s.pending.iter().any(|x| x.held && x.releasable)).cloned().collect()).unwrap_or_default();
    for s in sessions.iter().filter(|s| super::jump::looking_at(s, hwnd)) {
        release(s);
    }
}

/// Esc and Back: leave the route or screen, then close.
pub fn escape() {
    let closed = app::with(|a| match &a.screen {
        Screen::List if a.route == Route::Activity => true,
        Screen::List => {
            a.go(Route::Activity);
            false
        }
        _ => {
            a.screen = Screen::List;
            false
        }
    });
    match closed {
        Some(true) => panel::hide(),
        _ => {
            super::chat::closed();
            panel::relayout();
        }
    }
}

/// Enter: open the top search result, send the composer, or submit a typed answer.
pub fn enter() {
    let focus = unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus() };
    if focus == panel::field(Field::Search) {
        if let Some(id) = app::with(|a| super::list::first_result(a)).flatten() {
            act(Act::Open(id));
        }
    } else if focus == panel::field(Field::Answer) || focus == panel::field(Field::Secret) {
        answer(|a, item, now| a.responder.submit_text(item, now));
        panel::relayout();
    } else if focus == panel::field(Field::Composer) {
        super::chat::send();
    }
}

/// A right-click on a row: rename, archive, open its terminal, or open a pull request for its branch.
pub fn context(act: Act) {
    let Act::Open(id) = act else { return };
    let key = app::with(|a| a.list.entries.iter().chain(&a.list.archived).find(|e| e.id == id).and_then(|e| e.session.clone())).flatten();
    let Some(key) = key else { return };
    let archived = app::with(|a| a.archived.contains(&key)).unwrap_or(false);
    let open = app::with(|a| a.open_groups.contains(&key)).unwrap_or(false);
    let has_subagents = app::with(|a| a.snapshot.session(&key).is_some_and(|s| !s.subagents.is_empty())).unwrap_or(false);
    let mut items: Vec<super::tray::Item> = vec![(1, "Show terminal", false), (2, "Rename session\u{2026}", false), (3, if archived { "Unarchive session" } else { "Archive session" }, false)];
    if has_subagents {
        items.push((4, if open { "Hide subagents" } else { "Show subagents" }, false));
    }
    let pr = super::pr::menu_items(&key.id);
    if !pr.is_empty() {
        items.push((0, "", false));
        items.extend(pr.iter().map(|(id, label)| (*id, label.as_str(), false)));
    }
    match super::tray::menu(panel::hwnd(), &items) {
        1 => jump(&key),
        2 => super::rename::ask(&key),
        3 => {
            app::with(|a| a.set_archived(&key, !archived));
            panel::relayout();
        }
        4 => self::act(Act::Subagents(key)),
        n if super::pr::owns(n) => {
            if let Some(s) = app::with(|a| a.snapshot.session(&key).cloned()).flatten() {
                super::pr::act(n, &s);
            }
        }
        _ => {}
    }
}

/// While the list is open with usage shown, Codex usage is read live once a minute, as on macOS: each read
/// runs a throwaway `codex app-server` for about a second, so it never runs with the panel closed or the
/// meters folded away.
fn read_codex_usage() {
    let due = app::with(|a| {
        let now = now_ms();
        let due = a.screen == Screen::List && now - a.codex_usage_at >= 60_000 && super::footer::shown();
        if due {
            a.codex_usage_at = now;
        }
        due
    })
    .unwrap_or(false);
    if due {
        super::call(serde_json::json!({"op": "codexUsage"}), super::chat::tag::USAGE);
    }
}

pub fn handoff_queued() -> bool {
    app::with(|a| a.chats.iter().any(|c| c.handoff.as_ref().is_some_and(|h| h["status"] == "queued"))).unwrap_or(false)
}

/// A handoff queued behind a running turn launches once the turn ends; checked every few seconds, open
/// or closed, and only while one is queued.
fn launch_queued_handoffs() {
    let queued = handoff_queued();
    let due = app::with(|a| {
        let now = now_ms();
        let due = queued && now - a.handoff_at >= 3000;
        if due {
            a.handoff_at = now;
        }
        due
    })
    .unwrap_or(false);
    if due {
        super::handoff::process();
    }
}

pub fn timer(id: usize) {
    match id {
        panel::TIMER_FAST => {
            let cmd = app::with(|a| a.responder.tick(now_ms())).flatten();
            if let Some(cmd) = cmd {
                super::send(&cmd);
                sync_answer();
            }
            pace();
            panel::relayout();
        }
        panel::TIMER_TICK if !panel::visible() => {
            if handoff_queued() {
                super::poll_chats();
                launch_queued_handoffs();
            } else {
                unsafe { KillTimer(panel::hwnd(), panel::TIMER_TICK) };
            }
        }
        panel::TIMER_TICK => {
            super::poll_chats();
            read_codex_usage();
            launch_queued_handoffs();
            panel::relayout();
        }
        panel::TIMER_TRANSCRIPT => super::chat::poll(),
        _ => {}
    }
}

/// Digits pick options on the card; Ctrl+F searches; Ctrl+U shows or hides usage.
pub fn key(vk: u32) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL};
    let ctrl = unsafe { GetKeyState(VK_CONTROL as i32) } < 0;
    if ctrl && vk == 'F' as u32 {
        act(Act::Search);
        return true;
    }
    if ctrl && vk == 'U' as u32 && app::with(|a| a.screen == Screen::List).unwrap_or(false) {
        act(Act::Usage);
        return true;
    }
    if !(('1' as u32)..=('9' as u32)).contains(&vk) || ctrl {
        return false;
    }
    let n = (vk - '1' as u32) as usize;
    let target = app::with(|a| {
        let (_, item, _, _) = super::cards::current(a)?;
        (item.held && item.kind == "question" && a.screen == Screen::List).then_some(item.id)
    })
    .flatten();
    match target {
        Some(id) => {
            act(Act::Pick(id, n));
            true
        }
        None => false,
    }
}

pub fn edited(field: Field, text: &str) {
    match field {
        Field::Search => {
            app::with(|a| {
                a.search = text.to_string();
                a.results = a.list.search(text);
                a.page = 0;
            });
            panel::relayout();
        }
        Field::Answer | Field::Secret => {
            app::with(|a| a.responder.free_text = text.to_string());
        }
        Field::Composer => super::chat::edited(text),
        Field::Transcript => {}
    }
}

/// A link clicked in a transcript or plan.
pub fn link(target: &str) {
    super::chat::link(target);
}

/// The panel stays open while a dialog or menu it opened has focus.
pub fn keeps_open() -> bool {
    super::rename::open() || super::chat::picking()
}

/// What the host does with a fresh snapshot: rebuild, announce new requests, and auto-show.
pub fn snapshot(s: crate::model::Snapshot) -> bool {
    let (new_request, finished) = app::with(|a| {
        a.snapshot = s;
        a.rebuild();
        let ids: Vec<u64> = a.snapshot.cards().iter().map(|(_, x)| x.id).collect();
        let new_request = ids.iter().any(|id| !a.seen.contains(id));
        a.seen = ids.into_iter().collect();
        // Done plays when a session the island already knew moves to finished, as on macOS: not for
        // sessions finished before launch, and not while monitoring is paused.
        use crate::model::State;
        let states: std::collections::HashMap<Key, State> = a.snapshot.sessions.iter().map(|s| (Key::new(&s.agent, &s.id), s.state)).collect();
        let finished = !a.snapshot.paused
            && a.states.as_ref().is_some_and(|old| states.iter().any(|(k, s)| *s == State::Finished && old.get(k).is_some_and(|o| *o != State::Finished)));
        a.states = Some(states);
        (new_request && !a.snapshot.paused, finished)
    })
    .unwrap_or((false, false));
    if new_request {
        super::sound::play(super::sound::Cue::Attention);
        if super::settings::flag("autoExpand", true) && !panel::visible() {
            panel::show(false);
        }
    } else if finished {
        super::sound::play(super::sound::Cue::Done);
    }
    if panel::visible() {
        panel::relayout();
    }
    new_request
}
