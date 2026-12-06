//! The panel: a borderless popup against the taskbar, beside the tray icon. Each screen lays itself out as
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
use windows_sys::Win32::UI::Shell::{ABM_GETTASKBARPOS, APPBARDATA, SHAppBarMessage};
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
}

thread_local! {
    static PANEL: RefCell<Option<Panel>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Panel) -> R) -> Option<R> {
    PANEL.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.as_mut().map(f)))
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
    let hwnd = unsafe { CreateWindowExW(ex, class.as_ptr(), wide("Agent Island").as_ptr(), WS_POPUP | WS_CLIPCHILDREN, 0, 0, 10, 10, std::ptr::null_mut(), std::ptr::null_mut(), instance, std::ptr::null()) };
    // Windows 11 rounds the corners and draws a hairline border; Windows 10 ignores both.
    unsafe {
        let round: u32 = 2; // DWMWCP_ROUND
        DwmSetWindowAttribute(hwnd, 33, (&round as *const u32).cast(), 4);
        let border: COLORREF = util::rgb(48, 48, 48);
        DwmSetWindowAttribute(hwnd, 34, (&border as *const COLORREF).cast(), 4);
    }
    let fields = FIELDS.iter().map(|f| (*f, super::fields::create(hwnd, *f))).collect();
    PANEL.with(|p| *p.borrow_mut() = Some(Panel { hwnd, items: vec![], buttons: vec![], map: vec![], fields, fonts: Fonts::default(), hidden_at: 0 }));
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
    relayout();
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

/// The work area beside the taskbar on its monitor, and the edge the taskbar is on.
fn anchor(width: i32, height: i32) -> (i32, i32) {
    let mut abd: APPBARDATA = unsafe { std::mem::zeroed() };
    abd.cbSize = std::mem::size_of::<APPBARDATA>() as u32;
    let has_bar = unsafe { SHAppBarMessage(ABM_GETTASKBARPOS, &mut abd) } != 0;
    let monitor = unsafe { MonitorFromRect(&abd.rc, MONITOR_DEFAULTTOPRIMARY) };
    let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    unsafe { GetMonitorInfoW(monitor, &mut mi) };
    let work = mi.rcWork;
    let gap = px(hwnd(), 12.0);
    let icon = super::tray::rect(super::host());
    let cx = icon.map_or(work.right - width / 2 - gap, |r| (r.left + r.right) / 2);
    let cy = icon.map_or(work.bottom - height / 2 - gap, |r| (r.top + r.bottom) / 2);
    let clamp_x = |x: i32| x.clamp(work.left + gap, (work.right - width - gap).max(work.left + gap));
    let clamp_y = |y: i32| y.clamp(work.top + gap, (work.bottom - height - gap).max(work.top + gap));
    match if has_bar { abd.uEdge } else { 3 } {
        0 => (work.left + gap, clamp_y(cy - height / 2)),   // ABE_LEFT
        1 => (clamp_x(cx - width / 2), work.top + gap),     // ABE_TOP
        2 => (work.right - width - gap, clamp_y(cy - height / 2)), // ABE_RIGHT
        _ => (clamp_x(cx - width / 2), work.bottom - height - gap), // ABE_BOTTOM
    }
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
    let chat = app::with(|a| matches!(a.screen, Screen::Chat(_) | Screen::Compose | Screen::Setup)).unwrap_or(false);
    let width = px(h, if chat { CHAT_WIDTH } else { LIST_WIDTH });
    let limit = (work_height() - px(h, 24.0)).min(px(h, if chat { 720.0 } else { 640.0 }));
    let dc = unsafe { GetDC(h) };
    let built = with(|p| {
        let mut frame = Frame { hwnd: h, dc, fonts: &mut p.fonts, width, items: vec![], fields: vec![], y: 0, limit };
        // A frame built without the app would be empty: skip the relayout instead.
        app::with(|a| super::screens::layout(a, &mut frame))?;
        Some((frame.items, frame.fields, frame.y))
    })
    .flatten();
    unsafe { ReleaseDC(h, dc) };
    let Some((items, fields, height)) = built else { return };
    sync(items, fields);
    let height = height.clamp(px(h, 120.0), limit);
    let (x, y) = anchor(width, height);
    unsafe {
        SetWindowPos(h, HWND_TOPMOST, x, y, width, height, SWP_NOACTIVATE);
        InvalidateRect(h, std::ptr::null(), 1);
    }
}

/// Reuse button windows in order, so focus stays put across a relayout when the controls didn't change.
fn sync(items: Vec<Item>, placed: Vec<(Field, RECT)>) {
    let Some((h, mut pool, fields)) = with(|p| (p.hwnd, std::mem::take(&mut p.buttons), p.fields.clone())) else { return };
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
        unsafe {
            SetWindowTextW(b, wide(name).as_ptr());
            SetWindowPos(b, std::ptr::null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            InvalidateRect(b, std::ptr::null(), 0);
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
                Kind::Button { .. } => {}
            }
        }
    });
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
        util::fill(dc, &r, color::PANEL);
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
            } else if !focus_visible() {
                focus_first();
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
