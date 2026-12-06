//! What each control does, and which screen lays itself out. State changes happen inside a short borrow
//! of the app; Win32 calls that may re-enter the panel (relayout, focus, menus) happen after it.
use super::app::{self, App, Screen};
use super::panel::{self, Act, Field, Frame};
use super::util::now_ms;
use crate::lines::Route;
use crate::model::Key;
use serde_json::json;
use windows_sys::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

/// Conversations and setup arrive in later changes; until then every screen is the list.
pub fn layout(app: &App, f: &mut Frame) {
    super::list::layout(app, f);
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
    pace();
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
        Act::NewChat => {}
        Act::Page(d) => {
            app::with(|a| a.page = (a.page as isize + d).max(0) as usize);
        }
        // Until conversations open in the panel, a row brings its session's terminal forward.
        Act::Open(id) => {
            let key = app::with(|a| a.list.entries.iter().chain(&a.list.archived).find(|e| e.id == id).and_then(|e| e.session.clone())).flatten();
            if let Some(key) = key {
                jump(&key);
            }
            return;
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
                super::fields::set_text(panel::field(Field::Answer), &a.responder.free_text);
            });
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
        Act::ReadPlan(id) => {
            let key = app::with(|a| a.snapshot.cards().into_iter().find(|(_, x)| x.id == id).map(|(s, _)| Key::new(&s.agent, &s.id))).flatten();
            if let Some(key) = key {
                jump(&key);
            }
            return;
        }
        Act::Custom(_) => {}
    }
    panel::relayout();
}

/// Bring the session's terminal or editor forward and get out of the way.
pub fn jump(key: &Key) {
    let session = app::with(|a| a.snapshot.session(key).cloned()).flatten();
    if let Some(s) = session {
        app::with(|a| a.acknowledge(key));
        if super::jump::to(&s) {
            panel::hide();
        }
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
        _ => panel::relayout(),
    }
}

/// Enter: open the top search result, send the composer, or submit a typed answer.
pub fn enter() {
    let focus = unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus() };
    if focus == panel::field(Field::Search) {
        if let Some(id) = app::with(|a| super::list::first_result(a)).flatten() {
            act(Act::Open(id));
        }
    } else if focus == panel::field(Field::Answer) {
        answer(|a, item, now| a.responder.submit_text(item, now));
        panel::relayout();
    }
}

/// A right-click on a row: rename, archive or open its terminal.
pub fn context(act: Act) {
    let Act::Open(id) = act else { return };
    let key = app::with(|a| a.list.entries.iter().chain(&a.list.archived).find(|e| e.id == id).and_then(|e| e.session.clone())).flatten();
    let Some(key) = key else { return };
    let archived = app::with(|a| a.archived.contains(&key)).unwrap_or(false);
    let open = app::with(|a| a.open_groups.contains(&key)).unwrap_or(false);
    let has_subagents = app::with(|a| a.snapshot.session(&key).is_some_and(|s| !s.subagents.is_empty())).unwrap_or(false);
    let mut items: Vec<super::tray::Item> = vec![(1, "Show terminal", false), (3, if archived { "Unarchive session" } else { "Archive session" }, false)];
    if has_subagents {
        items.push((4, if open { "Hide subagents" } else { "Show subagents" }, false));
    }
    match super::tray::menu(panel::hwnd(), &items) {
        1 => jump(&key),
        3 => {
            app::with(|a| a.set_archived(&key, !archived));
            panel::relayout();
        }
        4 => self::act(Act::Subagents(key)),
        _ => {}
    }
}

pub fn timer(id: usize) {
    match id {
        panel::TIMER_FAST => {
            let cmd = app::with(|a| a.responder.tick(now_ms())).flatten();
            if let Some(cmd) = cmd {
                super::send(&cmd);
            }
            pace();
            panel::relayout();
        }
        panel::TIMER_TICK => {
            super::poll_chats();
            panel::relayout();
        }
        _ => {}
    }
}

/// Digits pick options on the card; Ctrl+F searches.
pub fn key(vk: u32) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL};
    let ctrl = unsafe { GetKeyState(VK_CONTROL as i32) } < 0;
    if ctrl && vk == 'F' as u32 {
        act(Act::Search);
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
        Field::Answer => {
            app::with(|a| a.responder.free_text = text.to_string());
        }
        Field::Composer | Field::Transcript => {}
    }
}

/// A link clicked in a transcript or plan; transcripts arrive with conversations.
pub fn link(_target: &str) {}

/// The panel stays open while a dialog it opened has focus; none yet.
pub fn keeps_open() -> bool {
    false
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

/// Keep the summary for `pause` in sync with the tray.
pub fn toggle_pause() {
    let paused = app::with(|a| a.snapshot.paused).unwrap_or(false);
    super::send(&json!({"type": "pause", "paused": !paused}));
}
