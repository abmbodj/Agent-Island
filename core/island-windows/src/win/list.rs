//! The session list screen: header, held-request card, paged rows and the usage footer, as on macOS.
use super::app::App;
use super::frame::{Act, Field, Frame, Look, RowLook};
use super::util::{self, Font, color, now_ms};
use crate::lines::{self, Line, Route};
use crate::entries::{self, EntryId, Pager};
use crate::model::{self, State, Tone};
use windows_sys::Win32::Foundation::{COLORREF, HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::*;

pub fn agent_name(agent: &str) -> &'static str {
    match agent {
        "codex" => "Codex",
        "cursor" => "Cursor",
        _ => "Claude",
    }
}

/// The agent's official mark in `r` (Claude's spark in clay, Codex's knot in ink), with an optional state
/// glyph on its corner on a notch-black disc, as macOS's `AgentMark` and `AgentBadge`.
pub fn draw_mark(dc: HDC, r: &RECT, agent: &str, badge: Option<State>, hwnd: HWND) {
    let c = super::gdip::Canvas::hdc(dc);
    let size = (r.right - r.left).min(r.bottom - r.top) as f32;
    super::gdip::mark(&c, agent, r.left as f32, r.top as f32, size);
    if let Some(state) = badge {
        let g = util::px(hwnd, 7.0) as f32;
        let pad = util::px(hwnd, 2.0) as f32;
        // Bottom-trailing corner, nudged out by 4 pt as on macOS.
        let x = r.left as f32 + size - g - pad + util::px(hwnd, 4.0) as f32;
        let y = r.top as f32 + size - g - pad + util::px(hwnd, 4.0) as f32;
        c.ellipse(x - pad, y - pad, g + pad * 2.0, g + pad * 2.0, super::gdip::argb(color::PANEL, 255));
        super::gdip::glyph(&c, agent, state, x, y, g);
    }
}

pub fn tint(tone: Tone) -> (COLORREF, Option<COLORREF>) {
    match tone {
        Tone::Attention => (color::AMBER, Some(color::AMBER_WASH)),
        Tone::Done => (color::GREEN, Some(color::GREEN_WASH)),
        Tone::Active => (color::INK, Some(color::LIFT_BLOCK)),
        Tone::Quiet => (color::MUTED, None),
    }
}

pub fn draw_row(dc: HDC, r: RECT, row: &RowLook, lift: Option<COLORREF>, fonts: &mut util::Fonts, hwnd: HWND) {
    let px = |d: f32| util::px(hwnd, d);
    if let Some(l) = lift.or(row.selected.then_some(color::LIFT_HOVER)) {
        util::round_fill(dc, &r, l, px(8.0));
    }
    // The agent's mark on a quiet tile (`AgentTile`): 15 pt in a 30 pt square, control radius.
    let tile = RECT { left: r.left + px(10.0), top: r.top + px(9.0), right: r.left + px(40.0), bottom: r.top + px(39.0) };
    let canvas = super::gdip::Canvas::hdc(dc);
    canvas.round_rect(tile.left as f32, tile.top as f32, (tile.right - tile.left) as f32, (tile.bottom - tile.top) as f32, px(8.0) as f32, super::gdip::argb(color::LIFT_INSET, 255));
    let m = px(15.0);
    let (mx, my) = (tile.left + (tile.right - tile.left - m) / 2, tile.top + (tile.bottom - tile.top - m) / 2);
    super::gdip::mark(&canvas, &row.agent, mx as f32, my as f32, m as f32);
    let left = tile.right + px(10.0);
    let right = r.right - px(10.0);
    let line = |top: f32, h: f32| RECT { left, top: r.top + px(top), right, bottom: r.top + px(top + h) };
    // Time, then the state pill, right-aligned; the title takes what's left and truncates, the state never does.
    let small = fonts.get(hwnd, Font::Small);
    let strong = fonts.get(hwnd, Font::SmallStrong);
    let time_w = util::measure(dc, &row.elapsed, small).max(px(26.0));
    let title_line = line(8.0, 20.0);
    util::text(dc, &row.elapsed, &title_line, small, color::MUTED, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
    // The state pill (`StatusPill`): its glyph and its word on a 20 pt capsule tinted by tone.
    let (pill_ink, pill_fill) = tint(row.tone);
    let label_w = util::measure(dc, row.status, strong);
    let pad = if pill_fill.is_some() { px(7.0) } else { 0 };
    let glyph = px(6.0);
    let glyph_w = glyph + px(5.0);
    let mid = (title_line.top + title_line.bottom) / 2;
    let pill = RECT { right: right - time_w - px(8.0), left: right - time_w - px(8.0) - label_w - glyph_w - pad * 2, top: mid - px(10.0), bottom: mid + px(10.0) };
    if let Some(f) = pill_fill {
        let h = (pill.bottom - pill.top) as f32;
        canvas.round_rect(pill.left as f32, pill.top as f32, (pill.right - pill.left) as f32, h, h / 2.0, super::gdip::argb(f, 255));
    }
    let gy = pill.top + (pill.bottom - pill.top - glyph) / 2;
    super::gdip::glyph(&canvas, &row.agent, row.state, (pill.left + pad) as f32, gy as f32, glyph as f32);
    drop(canvas);
    let label = RECT { left: pill.left + pad + glyph_w, right: pill.right - pad, ..pill };
    util::text(dc, row.status, &label, strong, pill_ink, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
    let title = RECT { right: pill.left - px(8.0), ..title_line };
    util::text(dc, &row.title, &title, fonts.get(hwnd, Font::Strong), color::INK, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
    let mut top = 30.0;
    if let Some(d) = &row.detail {
        util::text(dc, d, &line(top, 18.0), fonts.get(hwnd, Font::Body), color::SECONDARY, DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS);
        top += 18.0;
    }
    if let Some(c) = &row.context {
        util::text(dc, c, &line(top, 16.0), small, color::MUTED, DT_LEFT | DT_SINGLELINE | DT_PATH_ELLIPSIS);
    }
}

fn home() -> String {
    std::env::var("USERPROFILE").unwrap_or_default()
}

fn row_look(app: &App, entry: &entries::Entry, show_provider: bool) -> RowLook {
    let session = entry.session.as_ref().and_then(|k| app.snapshot.session(k));
    let (status, tone) = model::status(entry.state, session.map(|s| s.pending.as_slice()).unwrap_or_default());
    let project = entry.project.hint.as_ref().map(|h| model::tilde(h, &home())).unwrap_or_else(|| entry.project.name());
    let context = if show_provider {
        Some(format!("{project} \u{b7} {}", agent_name(&entry.agent)))
    } else {
        (project != entry.title).then_some(project)
    };
    let selected = app.route == Route::Search && app.results.first().map(|e| &e.id) == Some(&entry.id);
    RowLook {
        agent: entry.agent.clone(),
        title: entry.title.clone(),
        context,
        status,
        state: entry.state,
        tone,
        elapsed: if entry.since > 0 { model::elapsed(entry.since, now_ms()) } else { String::new() },
        detail: model::detail(entry.state, session),
        selected,
    }
}

fn accessible(row: &RowLook) -> String {
    let mut parts = vec![row.title.clone(), row.status.to_string()];
    parts.extend(row.detail.clone());
    parts.extend(row.context.clone());
    parts.join(", ")
}

fn header(app: &App, f: &mut Frame) {
    let top = f.y;
    let h = f.px(30.0);
    let mut x = f.px(8.0);
    let icon = f.px(26.0);
    let at = |x: i32, w: i32| RECT { left: x, top: top + (h - icon) / 2, right: x + w, bottom: top + (h + icon) / 2 };
    if app.route != Route::Activity {
        f.button(at(x, icon), Look::Icon('\u{E72B}'), Act::Back, "Back");
        x += icon + f.px(4.0);
    }
    let right_end = f.width - f.px(8.0);
    if app.route == Route::Search {
        f.field(Field::Search, RECT { left: x, top: top + f.px(3.0), right: right_end, bottom: top + h - f.px(3.0) });
    } else {
        let title = lines::heading(&app.list, &app.route);
        let tw = f.measure(&title, Font::Heading);
        f.text(RECT { left: x, top, right: x + tw + 2, bottom: top + h }, title, Font::Heading, color::INK, DT_VCENTER | DT_SINGLELINE);
        if app.route == Route::Activity {
            let summary = lines::activity_summary(&app.list);
            f.text(RECT { left: x + tw + f.px(8.0), top, right: right_end - 2 * icon, bottom: top + h }, summary, Font::Body, color::SECONDARY, DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
            f.button(at(right_end - icon, icon), Look::Icon('\u{E710}'), Act::NewChat, "New chat");
        }
        let search_x = right_end - icon * if app.route == Route::Activity { 2 } else { 1 } - f.px(2.0);
        f.button(at(search_x, icon), Look::Icon('\u{E721}'), Act::Search, "Search chats (Ctrl+F)");
    }
    f.y += h;
}

fn line(app: &App, l: &Line, f: &mut Frame) {
    let r = f.row(f.y, l.height());
    match l {
        Line::Title(t) => {
            let r = RECT { left: r.left + f.px(10.0), top: r.top + f.px(5.0), ..r };
            f.text(r, t.clone(), Font::SmallStrong, color::SECONDARY, DT_VCENTER | DT_SINGLELINE);
        }
        Line::Entry { entry, show_provider, indented, .. } => {
            let look = row_look(app, entry, *show_provider);
            let name = accessible(&look);
            let r = RECT { left: r.left + if *indented { f.px(12.0) } else { 0 }, ..r };
            f.button(r, Look::Row(look), Act::Open(entry.id.clone()), name);
        }
        Line::Subagent { parent, index } => {
            if let Some(sub) = app.snapshot.session(parent).and_then(|s| s.subagents.get(*index)) {
                let kind = if sub.kind.is_empty() { "Subagent" } else { &sub.kind };
                let state = if sub.done { "done" } else { sub.activity.as_str() };
                let text = format!("\u{2514} {kind}  {state}");
                let r = RECT { left: r.left + f.px(50.0), ..r };
                f.text(r, text, Font::Small, color::SECONDARY, DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
            }
        }
        Line::Browse(title, route) => {
            let w = f.measure(title, Font::Body) + f.px(30.0);
            let r = RECT { right: r.left + w, top: r.top + f.px(1.0), bottom: r.bottom - f.px(2.0), ..r };
            let label = format!("{title}  \u{203A}");
            f.button(r, Look::Plain { label: label.clone(), font: Font::Body, color: color::INK, fill: None, left: true }, Act::Route(route.clone()), title.clone());
        }
        Line::Project(group) => {
            let open = app.expanded_project.as_deref() == Some(group.project.id.as_str());
            let n = group.entries.len();
            let label = format!("{} {}    {n}", if open { "\u{25BE}" } else { "\u{25B8}" }, group.project.name());
            let name = format!("{}, {n} {}{}, {}", group.project.name(), if n == 1 { "chat" } else { "chats" }, group.project.hint.as_ref().map(|h| format!(", {h}")).unwrap_or_default(), if open { "expanded" } else { "collapsed" });
            f.button(r, Look::Plain { label, font: Font::Body, color: color::INK, fill: None, left: true }, Act::Project(group.project.id.clone()), name);
        }
    }
    f.y += f.px(l.height());
}

pub fn layout(app: &App, f: &mut Frame) {
    f.y = f.px(4.0);
    super::cards::layout(app, f);
    header(app, f);
    let footer = super::footer::height(app, f);
    let room = f.limit - f.y - footer - f.px(14.0);
    let all = lines::build(&app.list, &app.snapshot, &lines::Context {
        route: app.route.clone(),
        open_groups: app.open_groups.clone(),
        expanded_project: app.expanded_project.clone(),
        search_results: &app.results,
        confirming_delete: app.confirming_delete,
        hinted: Default::default(),
    });
    // A card that leaves less than one row hides the rows until it closes.
    if room >= f.px(lines::TITLE + lines::ROW + 32.0) {
        let heights: Vec<f32> = all.iter().map(|l| f.px(l.height()) as f32).collect();
        let keeps: Vec<bool> = all.iter().map(Line::keeps_with_next).collect();
        let pager = Pager::new(&heights, room as f32, f.px(lines::PAGE_CONTROL) as f32, &keeps);
        let page = app.page.min(pager.pages.len() - 1);
        for l in &all[pager.pages[page].clone()] {
            line(app, l, f);
        }
        if pager.pages.len() > 1 {
            page_control(f, page, pager.pages.len());
        }
    }
    super::footer::layout(app, f);
    f.y += f.px(10.0);
}

fn page_control(f: &mut Frame, page: usize, count: usize) {
    let h = f.px(lines::PAGE_CONTROL);
    let icon = f.px(26.0);
    let mid = f.width / 2;
    let top = f.y + (h - icon) / 2;
    let label = format!("{} of {count}", page + 1);
    let lw = f.measure(&label, Font::Small) + f.px(16.0);
    f.text(RECT { left: mid - lw / 2, top: f.y, right: mid + lw / 2, bottom: f.y + h }, label, Font::Small, color::SECONDARY, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    if page > 0 {
        f.button(RECT { left: mid - lw / 2 - icon, top, right: mid - lw / 2, bottom: top + icon }, Look::Icon('\u{E76B}'), Act::Page(-1), "Previous page");
    }
    if page + 1 < count {
        f.button(RECT { left: mid + lw / 2, top, right: mid + lw / 2 + icon, bottom: top + icon }, Look::Icon('\u{E76C}'), Act::Page(1), "Next page");
    }
    f.y += h;
}

/// Entries the current route shows, for keyboard selection in search.
pub fn first_result(app: &App) -> Option<EntryId> {
    app.results.first().map(|e| e.id.clone())
}

pub fn is_quiet(state: State) -> bool {
    !matches!(state, State::NeedsInput | State::Working | State::Finished)
}
