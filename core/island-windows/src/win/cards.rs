//! The held-request card at the top of the list: approvals, questions, plans and requests answered in the
//! agent itself, one at a time with a stepper. A response waits out a 2 s undo window (see `respond`).
use super::app::App;
use super::list::agent_name;
use super::frame::{Act, Field, Frame, Look};
use super::util::{Font, color, now_ms};
use crate::model::{Attention, Key, Session};
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::*;

/// The card on show, clamped to the current list of held requests.
pub fn current(app: &App) -> Option<(&Session, &Attention, usize, usize)> {
    let cards = app.snapshot.cards();
    let n = cards.len();
    let i = app.responder.card_index.min(n.checked_sub(1)?);
    let (s, a) = cards[i];
    Some((s, a, i, n))
}

fn response(f: &mut Frame, app: &App, x: i32, y: i32, h: i32, id: &str, a: &Attention, title: &str, act: Act, primary: bool) -> i32 {
    let mine = app.responder.staged.as_ref().is_some_and(|s| s.id == a.id && s.button == id);
    if mine {
        // The pressed control becomes the undo, showing the time left.
        let left = (app.responder.remaining(now_ms()) * 2.0).ceil() as i32;
        return f.chip(x, y, h, &format!("Undo ({left}s)"), Act::Undo, true);
    }
    f.chip(x, y, h, title, act, primary)
}

pub fn layout(app: &App, f: &mut Frame) {
    if let Some((text, _)) = app.responder.receipt {
        let r = f.row(f.y, 28.0);
        f.text(RECT { left: r.left + f.px(12.0), ..r }, format!("\u{2713} {text}"), Font::Strong, color::GREEN, DT_VCENTER | DT_SINGLELINE);
        f.y += f.px(30.0);
    }
    let Some((session, item, index, count)) = current(app) else { return };
    let gutter = f.px(12.0);
    let left = f.px(8.0) + gutter;
    let right = f.width - f.px(8.0) - gutter;
    let top = f.y;
    let start = f.items.len();
    f.y += f.px(10.0);
    header(app, f, session, item, index, count, left, right);
    f.y += f.px(8.0);
    let key = Key::new(&session.agent, &session.id);
    let agent = agent_name(&session.agent);
    if item.is_plan() {
        f.para(left, right, &item.title, Font::Title, color::INK, 3);
        f.y += f.px(6.0);
        f.para(left, right, &format!("Review the proposal, then continue in {agent}."), Font::Body, color::SECONDARY, 2);
        f.y += f.px(8.0);
        let h = f.px(28.0);
        let w = f.chip(left, f.y, h, "Read plan", Act::ReadPlan(item.id), false);
        f.chip(left + w + f.px(8.0), f.y, h, &format!("Answer in {agent}"), Act::AnswerIn(key), true);
        f.y += h;
    } else if !item.held {
        let q = item.questions.first().map(|q| q.question.clone()).unwrap_or_else(|| if item.kind == "question" { "Asks a question in the session".into() } else { item.title.clone() });
        f.para(left, right, &q, Font::Title, color::INK, 4);
        note_and_detail(f, item, left, right, 2);
        f.y += f.px(6.0);
        f.para(left, right, &format!("Answer it in {agent}."), Font::Body, color::SECONDARY, 2);
        f.y += f.px(8.0);
        let h = f.px(28.0);
        let label = "Open session";
        let w = f.measure(label, Font::Strong) + f.px(20.0);
        f.chip(right - w, f.y, h, label, Act::AnswerIn(key), true);
        f.y += h;
    } else if item.kind == "question" {
        question(app, f, item, left, right);
    } else {
        f.para(left, right, &item.title, Font::Title, color::INK, 3);
        note_and_detail(f, item, left, right, 6);
        if let Some(d) = &item.diff {
            f.y += f.px(4.0);
            let text = format!("+{}  \u{2212}{}", d.added, d.removed);
            f.text(RECT { left, top: f.y, right, bottom: f.y + f.px(18.0) }, text, Font::SmallStrong, color::SECONDARY, DT_SINGLELINE);
            f.y += f.px(18.0);
            let preview: String = d.text.lines().take(8).collect::<Vec<_>>().join("\n");
            f.para(left, right, &preview, Font::Mono, color::SECONDARY, 8);
        }
        f.y += f.px(10.0);
        let h = f.px(28.0);
        let mut x = left;
        x += response(f, app, x, f.y, h, "deny", item, "Deny", Act::Deny(item.id), false) + f.px(8.0);
        // Only a request held while you were away can go back to the agent's own prompt.
        if item.releasable {
            f.chip(x, f.y, h, &format!("Answer in {agent}"), Act::AnswerIn(key), false);
        }
        // Allow sits at the right edge, Allow for session beside it.
        let allow_w = f.measure("Allow", Font::Strong) + f.px(20.0);
        let mut rx = right - allow_w;
        response(f, app, rx, f.y, h, "allow", item, "Allow", Act::Allow(item.id), true);
        if item.can_allow_session {
            let sw = f.measure("Allow for session", Font::Strong) + f.px(20.0);
            rx -= sw + f.px(8.0);
            response(f, app, rx, f.y, h, "session", item, "Allow for session", Act::AllowSession(item.id), false);
        }
        f.y += h;
    }
    f.y += f.px(12.0);
    // The card's backing goes under everything it holds.
    let backing = super::frame::Item { r: RECT { left: f.px(8.0), top, right: f.width - f.px(8.0), bottom: f.y }, kind: super::frame::Kind::Fill { color: color::LIFT_INSET, radius: f.px(12.0) } };
    f.items.insert(start, backing);
    f.y += f.px(6.0);
}

fn header(app: &App, f: &mut Frame, session: &Session, item: &Attention, index: usize, count: usize, left: i32, right: i32) {
    let h = f.px(20.0);
    let top = f.y;
    let key = Key::new(&session.agent, &session.id);
    let title = app.title(&key, &session.project);
    let project = crate::model::Project::new(session.project_root.as_deref().unwrap_or(&session.cwd)).name();
    let mut right_edge = right;
    if count > 1 {
        let icon = f.px(20.0);
        f.button(RECT { left: right_edge - icon, top, right: right_edge, bottom: top + icon }, Look::Icon('\u{E76C}'), Act::Card(1), "Next request");
        let label = format!("{} of {count}", index + 1);
        let lw = f.measure(&label, Font::Small) + f.px(8.0);
        f.text(RECT { left: right_edge - icon - lw, top, right: right_edge - icon, bottom: top + h }, label, Font::Small, color::SECONDARY, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        f.button(RECT { left: right_edge - icon * 2 - lw, top, right: right_edge - icon - lw, bottom: top + icon }, Look::Icon('\u{E76B}'), Act::Card(-1), "Previous request");
        right_edge -= icon * 2 + lw + f.px(6.0);
    }
    // As macOS's `AgentBadge`: the agent's mark with the needs-you glyph on its corner.
    let m = f.px(13.0);
    f.mark(RECT { left, top: top + (h - m) / 2, right: left + m, bottom: top + (h - m) / 2 + m }, &session.agent, Some(crate::model::State::NeedsInput));
    let mut line = format!("{title}  \u{b7}  {project}");
    if let Some(sub) = &item.subagent {
        line.push_str(&format!("  \u{b7}  {sub} subagent"));
    }
    f.text(RECT { left: left + f.px(20.0), top, right: right_edge, bottom: top + h }, line, Font::SmallStrong, color::SECONDARY, DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
    f.y += h;
}

fn note_and_detail(f: &mut Frame, item: &Attention, left: i32, right: i32, detail_lines: usize) {
    if let Some(n) = item.note.as_deref().filter(|n| !n.is_empty()) {
        f.y += f.px(4.0);
        f.para(left, right, n, Font::Body, color::SECONDARY, 4);
    }
    if !item.detail.is_empty() {
        f.y += f.px(6.0);
        f.para(left, right, &item.detail, Font::Mono, color::SECONDARY, detail_lines);
    }
}

fn question(app: &App, f: &mut Frame, item: &Attention, left: i32, right: i32) {
    let Some(q) = app.responder.question(item) else {
        // A question request that came with no questions: only its title to show.
        f.para(left, right, &item.title, Font::Title, color::INK, 3);
        return;
    };
    // A chosen option waits out its undo window with its question still current.
    let staged = app.responder.staged.as_ref().filter(|s| s.id == item.id && s.button.starts_with("option")).map(|s| s.button.clone());
    if !q.header.is_empty() || item.questions.len() > 1 {
        let pos = item.questions.iter().position(|x| x == q).unwrap_or(0) + 1;
        let label = if item.questions.len() > 1 { format!("{}  \u{b7}  Question {pos} of {}", q.header, item.questions.len()) } else { q.header.clone() };
        f.para(left, right, label.trim_start_matches("  \u{b7}  "), Font::SmallStrong, color::SECONDARY, 1);
        f.y += f.px(4.0);
    }
    f.para(left, right, &q.question, Font::Title, color::INK, 5);
    f.y += f.px(8.0);
    for (n, opt) in q.options.iter().enumerate() {
        let picked = app.responder.picked(item, &opt.label) || staged.as_deref() == Some(format!("option{n}").as_str());
        let number = if n < 9 { format!("{}", n + 1) } else { String::new() };
        let mark = if q.multi_select { if picked { "\u{2611}" } else { "\u{2610}" } } else { number.as_str() };
        let label = if opt.description.is_empty() { format!("{mark}   {}", opt.label) } else { format!("{mark}   {}  \u{2014}  {}", opt.label, opt.description) };
        let h = f.px(30.0);
        let name = format!("Option {}: {}{}", n + 1, opt.label, if picked { ", selected" } else { "" });
        f.button(RECT { left, top: f.y, right, bottom: f.y + h }, Look::Plain { label, font: Font::Body, color: color::INK, fill: Some(if picked { color::LIFT_HOVER } else { color::LIFT_BLOCK }), left: true }, Act::Pick(item.id, n), name);
        f.y += h + f.px(4.0);
    }
    f.y += f.px(4.0);
    let h = f.px(28.0);
    if let Some(button) = staged {
        response(f, app, left, f.y, h, &button, item, "", Act::Undo, true);
        f.y += h;
        return;
    }
    if q.allows_other || q.options.is_empty() {
        let submit_w = f.measure("Submit", Font::Strong) + f.px(20.0);
        let field = if q.secret { Field::Secret } else { Field::Answer };
        f.field(field, RECT { left, top: f.y + f.px(2.0), right: right - submit_w - f.px(8.0), bottom: f.y + h - f.px(2.0) });
        response(f, app, right - submit_w, f.y, h, "other", item, "Submit", Act::SubmitText(item.id), !q.multi_select);
        f.y += h + f.px(6.0);
    }
    if q.multi_select {
        let w = f.measure("Submit", Font::Strong) + f.px(20.0);
        response(f, app, right - w, f.y, h, "submit", item, "Submit", Act::SubmitPicks(item.id), true);
        f.y += h;
    }
}
