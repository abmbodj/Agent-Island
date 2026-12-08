//! The panel: the island's open state, a borderless popup that drops from the notch at the top centre of
//! the display and sits on the island's silhouette, clipped just inside it. Each screen lays itself out as
//! a list of items; labels and fills are painted by the panel, and every control is a real child window
//! (an owner-drawn BUTTON, an EDIT or a RichEdit), so Narrator names them and Tab moves between them.
use super::app::{self, Screen};
use super::util::{self, Font, Fonts, color, px, wide};
use crate::lines::Route;
use std::cell::RefCell;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_NOFOCUSRECT, ODS_SELECTED};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetActiveWindow, GetFocus, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "AgentIslandPanel";
const FIRST_BUTTON: i32 = 1000;
pub const TIMER_TICK: usize = 1;
pub const TIMER_FAST: usize = 2;
pub const TIMER_TRANSCRIPT: usize = 3;
pub const LIST_WIDTH: f32 = 440.0;
pub const CHAT_WIDTH: f32 = 640.0;

pub use super::frame::{Act, FIELDS, Field, Frame, Item, Kind, Look};

struct Panel {
    hwnd: HWND,
    items: Vec<Item>,
    buttons: Vec<HWND>,
    /// Item index for each button control.
    map: Vec<usize>,
    fields: Vec<(Field, HWND)>,
    fonts: Fonts,
    /// When the panel last hid because it lost focus, so the tray click that caused it doesn't reopen it.
    hidden_at: u32,
    /// The window rect and field rects of the last layout, to skip a relayout that changes nothing.
    placed: Option<(RECT, Vec<(Field, RECT)>)>,
}

fn same_rect(a: &RECT, b: &RECT) -> bool {
    (a.left, a.top, a.right, a.bottom) == (b.left, b.top, b.right, b.bottom)
}

fn same_item(a: &Item, b: &Item) -> bool {
    same_rect(&a.r, &b.r) && a.kind == b.kind
}

thread_local! {
    static PANEL: RefCell<Option<Panel>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Panel) -> R) -> Option<R> {
    PANEL.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.as_mut().map(f)))
}

/// Whether a working glyph is in view: its row breathes.
pub fn breathing() -> bool {
    with(|p| p.items.iter().any(|i| matches!(&i.kind, Kind::Button { look: Look::Row(r), .. } if r.state == crate::model::State::Working))).unwrap_or(false)
}

/// One frame of motion: redraw the rows whose glyph breathes, and Mote mid-blink.
pub fn breathe() {
    let (h, rows) = with(|p| {
        let rows: Vec<HWND> = p
            .map
            .iter()
            .enumerate()
            .filter(|(_, i)| matches!(&p.items[**i].kind, Kind::Button { look: Look::Row(r), .. } if r.state == crate::model::State::Working))
            .map(|(n, _)| p.buttons[n])
            .collect();
        (p.hwnd, rows)
    })
    .unwrap_or((std::ptr::null_mut(), vec![]));
    for b in rows {
        unsafe { InvalidateRect(b, std::ptr::null(), 0) };
    }
    if super::gdip::blinking() {
        let band = px(h, super::island::BAND);
        let r = RECT { left: 0, top: 0, right: band * 2, bottom: band };
        unsafe { InvalidateRect(h, &r, 0) };
    }
}

pub fn hwnd() -> HWND {
    with(|p| p.hwnd).unwrap_or(std::ptr::null_mut())
}

pub fn visible() -> bool {
    let h = hwnd();
    !h.is_null() && unsafe { IsWindowVisible(h) } != 0
}

fn create() -> HWND {
    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    let class = wide(CLASS);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(proc),
        hInstance: instance,
        hCursor: unsafe { LoadCursorW(std::ptr::null_mut(), IDC_ARROW) },
        lpszClassName: class.as_ptr(),
        ..unsafe { std::mem::zeroed() }
    };
    unsafe { RegisterClassExW(&wc) };
    let ex = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_CONTROLPARENT;
    // Owned by the island, so it always sits above the silhouette it's clipped to.
    let hwnd = unsafe { CreateWindowExW(ex, class.as_ptr(), wide("Agent Island").as_ptr(), WS_POPUP | WS_CLIPCHILDREN, 0, 0, 10, 10, super::island::hwnd(), std::ptr::null_mut(), instance, std::ptr::null()) };
    // The island draws the shape: Windows 11's own rounded corners and border would fight it.
    unsafe {
        let round: u32 = 1; // DWMWCP_DONOTROUND
        DwmSetWindowAttribute(hwnd, 33, (&round as *const u32).cast(), 4);
        let border: COLORREF = 0xFFFF_FFFE; // DWMWA_COLOR_NONE
        DwmSetWindowAttribute(hwnd, 34, (&border as *const COLORREF).cast(), 4);
    }
    // Focus rectangles show once the keyboard is used (Tab), not on clicks, as macOS's focus ring.
    unsafe { SendMessageW(hwnd, WM_CHANGEUISTATE, (UIS_SET | (UISF_HIDEFOCUS << 16)) as WPARAM, 0) };
    let fields = FIELDS.iter().map(|f| (*f, super::fields::create(hwnd, *f))).collect();
    PANEL.with(|p| *p.borrow_mut() = Some(Panel { hwnd, items: vec![], buttons: vec![], map: vec![], fields, fonts: Fonts::default(), hidden_at: 0, placed: None }));
    hwnd
}

/// Open the panel. `activate` takes focus (a click or the hotkey); an auto-show for attention doesn't.
pub fn show(activate: bool) {
    let mut h = hwnd();
    if h.is_null() {
        h = create();
    }
    if !visible() {
        unsafe {
            SetTimer(h, TIMER_TICK, 1000, None);
        }
        super::poll_chats();
        super::pr::refresh();
    }
    let was = visible();
    relayout();
    // The silhouette clips the panel before it shows, then grows from the notch.
    super::island::opened(Some(window_rect(h)), activate);
    if was && activate {
        super::island::pinned();
    }
    unsafe {
        ShowWindow(h, if activate { SW_SHOW } else { SW_SHOWNOACTIVATE });
        if activate {
            SetForegroundWindow(h);
            focus_first();
        }
    }
}

/// Close the panel. Like macOS, it opens again on the activity list, not where it was left.
pub fn hide() {
    let h = hwnd();
    if h.is_null() {
        return;
    }
    unsafe {
        ShowWindow(h, SW_HIDE);
        SetWindowRgn(h, std::ptr::null_mut(), 0);
    }
    super::island::opened(None, false);
    unsafe {
        // A handoff queued behind a running turn still launches when the turn ends; the tick keeps
        // checking for it while the panel is closed, and stops once none is queued.
        if !super::screens::handoff_queued() {
            KillTimer(h, TIMER_TICK);
        }
    }
    super::chat::closed();
    app::with(|a| {
        if a.screen != Screen::Setup {
            a.screen = Screen::List;
        }
        a.go(Route::Activity);
        a.expanded_project = None;
        a.confirming_delete = None;
    });
}

/// The tray click: open, or close if open. A click that just closed the panel by taking focus away from it
/// doesn't open it again.
pub fn toggle() {
    let recently_hidden = with(|p| unsafe { GetTickCount() }.wrapping_sub(p.hidden_at) < 400).unwrap_or(false);
    if visible() {
        hide();
    } else if !recently_hidden {
        show(true);
    }
}

/// Whether keyboard focus is on a control the user can see in the panel.
fn focus_visible() -> bool {
    let focus = unsafe { GetFocus() };
    let h = hwnd();
    !focus.is_null() && !h.is_null() && unsafe { IsChild(h, focus) } != 0 && unsafe { IsWindowVisible(focus) } != 0
}

/// Enter on a focused panel button presses it; returns false when focus isn't on one.
pub fn press_focused() -> bool {
    let focus = unsafe { GetFocus() };
    let id = unsafe { GetDlgCtrlID(focus) };
    let is_button = with(|p| p.buttons.contains(&focus)).unwrap_or(false);
    match act_of(id).filter(|_| is_button) {
        Some((act, _)) => {
            super::screens::act(act);
            true
        }
        None => false,
    }
}

fn focus_first() {
    let first = with(|p| p.buttons.iter().copied().find(|b| unsafe { IsWindowVisible(*b) } != 0)).flatten();
    let search = with(|p| p.fields.iter().find(|(f, _)| *f == Field::Search).map(|(_, h)| *h)).flatten();
    let wants_search = app::with(|a| a.route == Route::Search && a.screen == Screen::List).unwrap_or(false);
    match (wants_search, search, first) {
        (true, Some(s), _) => unsafe { SetFocus(s); },
        (_, _, Some(b)) => unsafe { SetFocus(b); },
        _ => {}
    }
}

fn window_rect(h: HWND) -> RECT {
    let mut r: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetWindowRect(h, &mut r) };
    r
}

/// The island's silhouette, as a region in the panel's own coordinates; the system owns it once set.
pub fn clip(region: HRGN) {
    let h = hwnd();
    if h.is_null() {
        unsafe { DeleteObject(region) };
        return;
    }
    unsafe { SetWindowRgn(h, region, 1) };
}

fn work_height() -> i32 {
    let mut r: RECT = unsafe { std::mem::zeroed() };
    unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut r as *mut RECT).cast(), 0) };
    r.bottom - r.top
}

/// Lay the current screen out again and resize the panel to fit it.
pub fn relayout() {
    let h = hwnd();
    if h.is_null() {
        return;
    }
    // A conversation (and Set Up) widens to 640; the list and the new-chat screen stay 440, as on macOS.
    let compose_new = super::chat::composing_new();
    let chat = app::with(|a| matches!(a.screen, Screen::Chat(_) | Screen::Setup) || (a.screen == Screen::Compose && !compose_new)).unwrap_or(false);
    let width = px(h, if chat { CHAT_WIDTH } else { LIST_WIDTH });
    let band = px(h, super::island::BAND);
    // Room below the notch band, as macOS's `panelMaxHeight` and `chatMaxHeight`.
    // Only the session list stops at 520; the new-chat screen grows with an open tray, as a chat does.
    let list = app::with(|a| a.screen == Screen::List).unwrap_or(true);
    let limit = (work_height() - band - px(h, 24.0)).min(px(h, if list { 520.0 } else { 720.0 }));
    let dc = unsafe { GetDC(h) };
    let built = with(|p| {
        let mut frame = Frame { hwnd: h, dc, fonts: &mut p.fonts, width, items: vec![], fields: vec![], y: 0, limit };
        // A frame built without the app would be empty: skip the relayout instead.
        app::with(|a| super::screens::layout(a, &mut frame))?;
        Some((frame.items, frame.fields, frame.y))
    })
    .flatten();
    unsafe { ReleaseDC(h, dc) };
    let Some((mut items, mut fields, height)) = built else { return };
    // Content starts under the notch band, as on macOS; the band itself stays empty but for Mote.
    for item in &mut items {
        item.r.top += band;
        item.r.bottom += band;
    }
    for (_, r) in &mut fields {
        r.top += band;
        r.bottom += band;
    }
    let height = height.clamp(px(h, 120.0), limit) + band;
    let r = super::island::panel_rect(width, height);
    // The polls relayout about once a second: when nothing moved or changed, touch nothing, or the whole
    // panel repaints and flickers.
    let unchanged = with(|p| {
        let same_items = p.items.len() == items.len() && p.items.iter().zip(&items).all(|(a, b)| same_item(a, b));
        let same_place = p.placed.as_ref().is_some_and(|(pr, pf)| {
            same_rect(pr, &r) && pf.len() == fields.len() && pf.iter().zip(&fields).all(|((fa, ra), (fb, rb))| fa == fb && same_rect(ra, rb))
        });
        same_items && same_place
    })
    .unwrap_or(false);
    if unchanged {
        return;
    }
    with(|p| p.placed = Some((r, fields.clone())));
    let moved = unsafe {
        let mut now: RECT = std::mem::zeroed();
        GetWindowRect(h, &mut now);
        !same_rect(&now, &r)
    };
    let painted = sync(items, fields);
    unsafe {
        if moved {
            SetWindowPos(h, HWND_TOPMOST, r.left, r.top, width, height, SWP_NOACTIVATE);
        }
        // Painting is double-buffered; WM_ERASEBKGND does nothing, so no erase.
        if moved || painted {
            InvalidateRect(h, std::ptr::null(), 0);
        }
    }
    if visible() && moved {
        super::island::opened(Some(r), false);
    }
}

/// Reuse button windows in order, so focus stays put across a relayout when the controls didn't change.
/// Only a button whose look or place changed repaints. Returns whether the panel's own drawing (text,
/// fills, marks) changed.
fn sync(items: Vec<Item>, placed: Vec<(Field, RECT)>) -> bool {
    let Some((h, mut pool, fields, old, old_map)) = with(|p| (p.hwnd, std::mem::take(&mut p.buttons), p.fields.clone(), std::mem::take(&mut p.items), std::mem::take(&mut p.map))) else { return true };
    let drawn = |v: &[Item]| v.iter().filter(|i| !matches!(i.kind, Kind::Button { .. })).cloned().collect::<Vec<_>>();
    let (a, b) = (drawn(&old), drawn(&items));
    let painted = a.len() != b.len() || a.iter().zip(&b).any(|(x, y)| !same_item(x, y));
    let mut map = vec![];
    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    for (i, item) in items.iter().enumerate() {
        let Kind::Button { name, .. } = &item.kind else { continue };
        let n = map.len();
        if n == pool.len() {
            let b = unsafe {
                CreateWindowExW(0, wide("BUTTON").as_ptr(), std::ptr::null(), WS_CHILD | WS_TABSTOP | BS_OWNERDRAW as u32, 0, 0, 0, 0, h, (FIRST_BUTTON + n as i32) as usize as HMENU, instance, std::ptr::null())
            };
            pool.push(b);
        }
        let b = pool[n];
        let r = item.r;
        let same = old_map.get(n).and_then(|i| old.get(*i)).is_some_and(|o| same_item(o, item));
        if !same {
            unsafe {
                SetWindowTextW(b, wide(name).as_ptr());
                SetWindowPos(b, std::ptr::null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW);
                InvalidateRect(b, std::ptr::null(), 0);
            }
        }
        map.push(i);
    }
    for b in &pool[map.len()..] {
        unsafe { ShowWindow(*b, SW_HIDE) };
    }
    for (f, w) in &fields {
        match placed.iter().find(|(p, _)| p == f) {
            Some((_, r)) => unsafe {
                SetWindowPos(*w, std::ptr::null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            },
            None => unsafe {
                ShowWindow(*w, SW_HIDE);
            },
        }
    }
    with(|p| {
        p.buttons = pool;
        p.map = map;
        p.items = items;
    });
    // A relayout can hide the focused control; focus then moves to the first visible one.
    if visible() && !focus_visible() && unsafe { GetActiveWindow() } == h {
        focus_first();
    }
    painted
}

pub fn field(f: Field) -> HWND {
    with(|p| p.fields.iter().find(|(x, _)| *x == f).map(|(_, h)| *h)).flatten().unwrap_or(std::ptr::null_mut())
}

fn paint(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
    let dc = unsafe { BeginPaint(hwnd, &mut ps) };
    let mut rc: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(hwnd, &mut rc) };
    // Double-buffered so a relayout never flickers.
    let mem = unsafe { CreateCompatibleDC(dc) };
    let bmp = unsafe { CreateCompatibleBitmap(dc, rc.right, rc.bottom) };
    let old = unsafe { SelectObject(mem, bmp) };
    util::fill(mem, &rc, color::PANEL);
    with(|p| {
        for item in &p.items {
            match &item.kind {
                Kind::Fill { color, radius } => util::round_fill(mem, &item.r, *color, *radius),
                Kind::Text { s, font, color, flags } => {
                    let f = p.fonts.get(hwnd, *font);
                    util::text(mem, s, &item.r, f, *color, *flags);
                }
                Kind::Mark { agent, badge } => super::list::draw_mark(mem, &item.r, agent, *badge, p.hwnd),
                Kind::Button { .. } => {}
            }
        }
    });
    super::island::draw_open_mote(mem, hwnd);
    unsafe {
        BitBlt(dc, 0, 0, rc.right, rc.bottom, mem, 0, 0, SRCCOPY);
        SelectObject(mem, old);
        DeleteObject(bmp);
        DeleteDC(mem);
        EndPaint(hwnd, &ps);
    }
}

fn draw_button(dis: &DRAWITEMSTRUCT) {
    let index = dis.CtlID as i32 - FIRST_BUTTON;
    with(|p| {
        let Some(item) = p.map.get(index as usize).and_then(|i| p.items.get(*i)) else { return };
        let Kind::Button { look, .. } = &item.kind else { return };
        let dc = dis.hDC;
        let r = dis.rcItem;
        let pressed = dis.itemState & ODS_SELECTED != 0;
        let focused = dis.itemState & ODS_FOCUS != 0;
        // A button sits on whatever surface is under it (the composer card, a card, the panel).
        let (cx, cy) = ((item.r.left + item.r.right) / 2, (item.r.top + item.r.bottom) / 2);
        let under = p.items.iter().rev().find_map(|i| match i.kind {
            Kind::Fill { color, .. } if i.r.left <= cx && cx < i.r.right && i.r.top <= cy && cy < i.r.bottom => Some(color),
            _ => None,
        });
        util::fill(dc, &r, under.unwrap_or(color::PANEL));
        let lift = if pressed { Some(color::LIFT_PRESS) } else if focused { Some(color::LIFT_HOVER) } else { None };
        let radius = px(p.hwnd, 6.0);
        match look {
            Look::Plain { label, font, color: ink, fill, left } => {
                if let Some(f) = lift.or(*fill) {
                    util::round_fill(dc, &r, if pressed && fill.is_some() { color::LIFT_PRESS } else { f }, radius);
                }
                let f = p.fonts.get(p.hwnd, *font);
                let inset = RECT { left: r.left + px(p.hwnd, 10.0), right: r.right - px(p.hwnd, 10.0), ..r };
                let align = if *left { DT_LEFT } else { DT_CENTER };
                util::text(dc, label, &inset, f, *ink, align | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
            }
            Look::Icon(c) => {
                if let Some(f) = lift {
                    util::round_fill(dc, &r, f, radius);
                }
                let f = p.fonts.get(p.hwnd, Font::Icon);
                util::text(dc, &c.to_string(), &r, f, color::INK, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            }
            Look::Toggle { glyph, label, shut } => {
                let ink = if focused || pressed { color::INK } else { color::SECONDARY };
                let g = RECT { right: r.left + px(p.hwnd, 14.0), ..r };
                util::text(dc, &glyph.to_string(), &g, p.fonts.get(p.hwnd, Font::Icon), ink, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                if *shut {
                    let c = super::gdip::Canvas::hdc(dc);
                    let (cx, cy, d) = ((g.left + g.right) as f32 / 2.0, (g.top + g.bottom) as f32 / 2.0, px(p.hwnd, 5.5) as f32);
                    c.lines(&[(cx - d, cy - d), (cx + d, cy + d)], px(p.hwnd, 1.2) as f32, super::gdip::argb(ink, 255));
                }
                let t = RECT { left: g.right + px(p.hwnd, 4.0), ..r };
                util::text(dc, label, &t, p.fonts.get(p.hwnd, Font::Small), ink, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            }
            Look::Chip { icon, label, detail, chevron, on, tint } => {
                // `PickerChip`: secondary at rest, ink under the pointer or while its tray is open.
                let base = under.unwrap_or(color::PANEL);
                let bg = if pressed || *on { Some(util::lift(base, 0.15)) } else if focused { Some(util::lift(base, 0.11)) } else { None };
                let radius = px(p.hwnd, 8.0);
                if let Some(b) = bg {
                    util::round_fill(dc, &r, b, radius);
                }
                if let Some(t) = tint {
                    let fill = util::mix(bg.unwrap_or(base), *t, 0.16);
                    let c = super::gdip::Canvas::hdc(dc);
                    let edge = util::mix(base, *t, 0.3);
                    let (x, y, w, h) = (r.left as f32 + 0.5, r.top as f32 + 0.5, (r.right - r.left) as f32 - 1.0, (r.bottom - r.top) as f32 - 1.0);
                    c.round_rect(x, y, w, h, radius as f32, super::gdip::argb(edge, 255));
                    c.round_rect(x + 1.0, y + 1.0, w - 2.0, h - 2.0, radius as f32 - 1.0, super::gdip::argb(fill, 255));
                }
                let f = p.fonts.get(p.hwnd, if tint.is_some() { Font::Strong } else { Font::Body });
                let mut x = r.left + px(p.hwnd, 7.0);
                let ink = tint.unwrap_or(if *on || focused || pressed { color::INK } else { color::SECONDARY });
                if let Some(g) = icon {
                    let w = px(p.hwnd, 12.0);
                    util::text(dc, &g.to_string(), &RECT { left: x, right: x + w, ..r }, p.fonts.get(p.hwnd, Font::Icon), ink, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                    x += w + px(p.hwnd, 5.0);
                }
                let end = if *chevron { r.right - px(p.hwnd, 20.0) } else { r.right - px(p.hwnd, 6.0) };
                if !label.is_empty() {
                    let w = util::measure(dc, label, f).min(end - x);
                    util::text(dc, label, &RECT { left: x, right: x + w + 1, ..r }, f, ink, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
                    x += w + px(p.hwnd, 5.0);
                }
                if let Some(d) = detail {
                    let quiet = tint.map_or(color::SECONDARY, |t| util::mix(base, t, 0.75));
                    let f = p.fonts.get(p.hwnd, Font::Body);
                    util::text(dc, d, &RECT { left: x, right: end + 1, ..r }, f, quiet, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
                }
                if *chevron {
                    let c = RECT { left: r.right - px(p.hwnd, 17.0), right: r.right - px(p.hwnd, 5.0), ..r };
                    let quiet = tint.map_or(color::SECONDARY, |t| util::mix(base, t, 0.7));
                    util::text(dc, if *on { "\u{E70E}" } else { "\u{E70D}" }, &c, p.fonts.get(p.hwnd, Font::Glyph8), quiet, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                }
            }
            Look::TrayRow { icon, name, detail, selected, hint } => {
                let base = under.unwrap_or(color::PANEL);
                if *hint || focused || pressed {
                    util::round_fill(dc, &r, util::lift(base, if pressed { 0.15 } else { 0.08 }), px(p.hwnd, 8.0));
                }
                let mut x = r.left + px(p.hwnd, 6.0);
                if let Some(g) = icon {
                    let w = px(p.hwnd, 14.0);
                    util::text(dc, &g.to_string(), &RECT { left: x, right: x + w, ..r }, p.fonts.get(p.hwnd, Font::Icon11), if *selected { color::INK } else { color::SECONDARY }, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                    x += w + px(p.hwnd, 8.0);
                }
                let check_w = px(p.hwnd, 14.0);
                let end = r.right - px(p.hwnd, 6.0) - check_w - px(p.hwnd, 8.0);
                let f = p.fonts.get(p.hwnd, if *selected { Font::Medium } else { Font::Body });
                let w = util::measure(dc, name, f).min(end - x);
                util::text(dc, name, &RECT { left: x, right: x + w + 1, ..r }, f, color::INK, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
                x += w + px(p.hwnd, 8.0);
                if !detail.is_empty() && x < end {
                    util::text(dc, detail, &RECT { left: x, right: end, ..r }, p.fonts.get(p.hwnd, Font::Small), color::SECONDARY, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
                }
                if *selected {
                    let c = RECT { left: r.right - px(p.hwnd, 6.0) - check_w, right: r.right - px(p.hwnd, 6.0), ..r };
                    util::text(dc, "\u{E73E}", &c, p.fonts.get(p.hwnd, Font::Icon), color::INK, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                }
            }
            Look::Switch { icon, name, detail, on } => {
                let base = under.unwrap_or(color::PANEL);
                let mut x = r.left + px(p.hwnd, 6.0);
                let w = px(p.hwnd, 14.0);
                util::text(dc, &icon.to_string(), &RECT { left: x, right: x + w, ..r }, p.fonts.get(p.hwnd, Font::Icon11), color::SECONDARY, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                x += w + px(p.hwnd, 8.0);
                let f = p.fonts.get(p.hwnd, Font::Body);
                let nw = util::measure(dc, name, f);
                util::text(dc, name, &RECT { left: x, right: x + nw + 1, ..r }, f, color::INK, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
                x += nw + px(p.hwnd, 8.0);
                // A mini switch, as AppKit draws `.controlSize(.mini)`: a capsule with a round knob.
                let (sw, sh) = (px(p.hwnd, 26.0), px(p.hwnd, 15.0));
                let sx = r.right - px(p.hwnd, 6.0) - sw;
                util::text(dc, detail, &RECT { left: x, right: sx - px(p.hwnd, 8.0), ..r }, p.fonts.get(p.hwnd, Font::Small), color::SECONDARY, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
                let sy = r.top + (r.bottom - r.top - sh) / 2;
                let c = super::gdip::Canvas::hdc(dc);
                let track = if *on { color::ACCENT } else { util::lift(base, if focused || pressed { 0.25 } else { 0.18 }) };
                c.round_rect(sx as f32, sy as f32, sw as f32, sh as f32, sh as f32 / 2.0, super::gdip::argb(track, 255));
                let k = sh as f32 - 2.0;
                let kx = if *on { (sx + sw) as f32 - 1.0 - k } else { sx as f32 + 1.0 };
                c.ellipse(kx, sy as f32 + 1.0, k, k, super::gdip::argb(util::rgb(235, 235, 235), 255));
            }
            Look::Pill { label, on } => {
                let base = under.unwrap_or(color::PANEL);
                if *on || pressed || focused {
                    let a = if *on { 0.15 } else if pressed { 0.12 } else { 0.06 };
                    util::round_fill(dc, &r, util::lift(base, a), px(p.hwnd, 6.0));
                }
                let f = p.fonts.get(p.hwnd, if *on { Font::Medium } else { Font::Body });
                util::text(dc, label, &r, f, if *on { color::INK } else { color::SECONDARY }, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
            }
            Look::Glyph { glyph, fill, ink } => {
                let s = (r.right - r.left).min(r.bottom - r.top);
                let c = RECT { left: r.left + (r.right - r.left - s) / 2, top: r.top + (r.bottom - r.top - s) / 2, right: 0, bottom: 0 };
                let c = RECT { right: c.left + s, bottom: c.top + s, ..c };
                match fill {
                    Some(f) => {
                        let canvas = super::gdip::Canvas::hdc(dc);
                        canvas.ellipse(c.left as f32, c.top as f32, s as f32, s as f32, super::gdip::argb(if pressed { color::SECONDARY } else { *f }, 255));
                    }
                    None => {
                        if let Some(l) = lift {
                            util::round_fill(dc, &r, l, radius);
                        }
                    }
                }
                util::text(dc, &glyph.to_string(), &c, p.fonts.get(p.hwnd, Font::Icon), *ink, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            }
            Look::Segment { agent, label, on } => {
                let bg = if pressed { Some(color::LIFT_PRESS) } else if *on { Some(color::LIFT_SELECTED) } else if focused { Some(color::LIFT_HOVER) } else { None };
                if let Some(b) = bg {
                    util::round_fill(dc, &r, b, (r.bottom - r.top) / 2);
                }
                let m = px(p.hwnd, 11.0);
                let x = r.left + px(p.hwnd, 8.0);
                let y = r.top + (r.bottom - r.top - m) / 2;
                super::list::draw_mark(dc, &RECT { left: x, top: y, right: x + m, bottom: y + m }, agent, None, p.hwnd);
                let f = p.fonts.get(p.hwnd, Font::Body);
                let t = RECT { left: x + m + px(p.hwnd, 5.0), ..r };
                util::text(dc, label, &t, f, if *on { color::INK } else { color::SECONDARY }, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            }
            Look::Row(row) => super::list::draw_row(dc, r, row, lift, &mut p.fonts, p.hwnd),
        }
        if focused && dis.itemState & ODS_NOFOCUSRECT == 0 {
            let fr = RECT { left: r.left + 1, top: r.top + 1, right: r.right - 1, bottom: r.bottom - 1 };
            unsafe { DrawFocusRect(dc, &fr) };
        }
    });
}

fn act_of(id: i32) -> Option<(Act, HWND)> {
    with(|p| {
        let i = *p.map.get((id - FIRST_BUTTON) as usize)?;
        match &p.items.get(i)?.kind {
            Kind::Button { act, .. } => Some((act.clone(), p.buttons[(id - FIRST_BUTTON) as usize])),
            _ => None,
        }
    })
    .flatten()
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        WM_DRAWITEM => {
            draw_button(unsafe { &*(lparam as *const DRAWITEMSTRUCT) });
            1
        }
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as i32;
            let code = ((wparam >> 16) & 0xFFFF) as u32;
            if id == IDCANCEL {
                super::screens::escape();
            } else if id == IDOK {
                super::screens::enter();
            } else if id >= FIRST_BUTTON && code == BN_CLICKED {
                if let Some((act, _)) = act_of(id) {
                    super::screens::act(act);
                }
            } else if super::fields::changed(lparam as HWND, code) {
                let from = lparam as HWND;
                let which = with(|p| p.fields.iter().find(|(_, h)| *h == from).map(|(f, _)| *f)).flatten();
                if let Some(f) = which.filter(|f| *f != Field::Transcript) {
                    super::screens::edited(f, &super::fields::text(from));
                }
            }
            0
        }
        WM_CONTEXTMENU => {
            let child = wparam as HWND;
            let id = unsafe { GetDlgCtrlID(child) };
            if let Some((act, _)) = act_of(id) {
                super::screens::context(act);
            }
            0
        }
        WM_NOTIFY => match super::fields::clicked_link(lparam) {
            Some(target) => {
                super::screens::link(&target);
                1
            }
            None => 0,
        },
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => super::fields::colors(wparam as HDC),
        WM_TIMER => {
            super::screens::timer(wparam);
            0
        }
        WM_ACTIVATE => {
            if (wparam & 0xFFFF) as u32 == WA_INACTIVE {
                if !super::screens::keeps_open() {
                    with(|p| p.hidden_at = unsafe { GetTickCount() });
                    hide();
                }
            } else {
                super::island::pinned();
                if !focus_visible() {
                    focus_first();
                }
            }
            0
        }
        WM_DPICHANGED => {
            let fields = with(|p| p.fields.clone()).unwrap_or_default();
            for (_, f) in fields {
                let font = util::font(hwnd, Font::Body);
                unsafe { SendMessageW(f, WM_SETFONT, font as WPARAM, 1) };
            }
            relayout();
            0
        }
        // Esc in a multiline field or Alt+F4 sends WM_CLOSE; the panel goes back or hides, never closes.
        WM_CLOSE => {
            super::screens::escape();
            0
        }
        WM_DESTROY => {
            PANEL.with(|p| {
                if let Ok(mut p) = p.try_borrow_mut() {
                    *p = None;
                }
            });
            0
        }
        WM_MOUSEACTIVATE => MA_ACTIVATE as LRESULT,
        // A click on the notch band closes the island, as on macOS.
        WM_LBUTTONDOWN => {
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            if y < px(hwnd, super::island::BAND) {
                hide();
            }
            0
        }
        // The open island's band is still the island: a right-click there shows its menu.
        WM_RBUTTONUP => {
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            if y < px(hwnd, super::island::BAND) {
                super::menu();
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Digit keys pick a card's options when focus isn't in a text field.
pub fn key(vk: u32) -> bool {
    let focus = unsafe { GetFocus() };
    let in_field = with(|p| p.fields.iter().any(|(_, h)| *h == focus)).unwrap_or(false);
    if in_field {
        return false;
    }
    super::screens::key(vk)
}
