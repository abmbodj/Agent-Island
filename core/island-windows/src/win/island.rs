//! The island: one black object at the top centre of the primary display, standing in for the Mac's notch.
//! Collapsed it is a notch with wings, as on a notched Mac: Mote's pocket and the amber count on the left
//! wing, a glyph per session on the right. Open, the same silhouette drops down around the panel, which
//! sits on top of it (owned, so always above) clipped one pixel inside its edge. The island is a layered
//! window with per-pixel alpha: its curves are smooth, and everything around it takes no clicks.
//!
//! Idle costs nothing: it redraws only on a snapshot, an open, a close or a resize, and its timers run only
//! during a hover, a peek, or the 250 ms the silhouette takes to move.
use super::gdip::{self, Canvas, Path};
use super::util::{color, wide};
use crate::model::{self, State};
use std::cell::RefCell;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
const WM_MOUSELEAVE: u32 = 0x02A3;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "AgentIslandNotch";
/// The stand-in for the hardware notch, in DIPs. Windows has no menu bar, so the band is about a title
/// bar's height, and narrower than a MacBook's notch so it covers less of the windows under it.
const NOTCH_W: f32 = 150.0;
pub const BAND: f32 = 28.0;
const DOT: f32 = 6.0;
const GAP: f32 = 6.0;
const PAD: f32 = 11.0;
const EAR: f32 = 6.0;
const MAX_DOTS: usize = 6;
const POCKET: f32 = 28.0;
/// The open panel's outer corner (`Radius.island`).
const ISLAND_RADIUS: f32 = 20.0;
/// The silhouette's travel, as `Motion.navigation`: ease-out-quint over 250 ms.
const DURATION: u32 = 250;

const TIMER_HOVER: usize = 1;
const TIMER_ANIM: usize = 2;
const TIMER_PEEK: usize = 3;
/// Breathing glyphs and Mote's blinks, at about 15 fps; runs only while something moves.
const TIMER_MOTION: usize = 4;
const MOTION_MS: u32 = 66;

/// The silhouette, in screen pixels: its sides, its bottom edge and the corner radius. The top is the
/// monitor's top edge, and both shoulders flare out by `EAR` there.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Shape {
    l: f32,
    r: f32,
    bottom: f32,
    radius: f32,
}

impl Shape {
    fn lerp(a: Shape, b: Shape, t: f32) -> Shape {
        let m = |x: f32, y: f32| x + (y - x) * t;
        Shape { l: m(a.l, b.l), r: m(a.r, b.r), bottom: m(a.bottom, b.bottom), radius: m(a.radius, b.radius) }
    }
}

struct Island {
    hwnd: HWND,
    shown: Shape,
    from: Shape,
    to: Shape,
    started: u32,
    animating: bool,
    /// The panel's rect while it's open (screen pixels).
    open: Option<RECT>,
    hovering: bool,
    /// Opened by hovering or for a new request, not clicked: it closes when the pointer leaves.
    peek: bool,
    /// Whether the pointer has been over the peeked panel yet; an auto-opened panel waits for it.
    entered: bool,
    hover_open: bool,
    /// A full-screen app is in front on this display: the collapsed island steps aside.
    hidden_for_fullscreen: bool,
    /// Mote's last mood: a change of pose blinks.
    mood: Option<model::Mood>,
    /// The motion timer is running.
    moving: bool,
    /// The silhouette and panel rect the panel was last clipped to: setting a window region repaints the
    /// whole panel, so it's set only when one of them changes.
    clipped: Option<(Shape, (i32, i32, i32, i32))>,
}

thread_local! {
    static ISLAND: RefCell<Option<Island>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Island) -> R) -> Option<R> {
    ISLAND.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.as_mut().map(f)))
}

pub fn hwnd() -> HWND {
    with(|i| i.hwnd).unwrap_or(std::ptr::null_mut())
}

fn monitor() -> RECT {
    let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    let pt = POINT { x: 0, y: 0 };
    unsafe { GetMonitorInfoW(MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY), &mut mi) };
    mi.rcMonitor
}

fn scale(h: HWND) -> f32 {
    let dpi = if h.is_null() { 96 } else { unsafe { GetDpiForWindow(h) } };
    dpi.max(96) as f32 / 96.0
}

pub fn create() {
    gdip::start();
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
    let m = monitor();
    let ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
    let hwnd = unsafe { CreateWindowExW(ex, class.as_ptr(), wide("Agent Island").as_ptr(), WS_POPUP, (m.left + m.right) / 2, m.top, 1, 1, std::ptr::null_mut(), std::ptr::null_mut(), instance, std::ptr::null()) };
    if hwnd.is_null() {
        return;
    }
    let s = scale(hwnd);
    let mid = (m.left + m.right) as f32 / 2.0;
    let notch = Shape { l: mid - NOTCH_W * s / 2.0, r: mid + NOTCH_W * s / 2.0, bottom: m.top as f32 + BAND * s, radius: (BAND * s / 3.0).min(10.0 * s) };
    ISLAND.with(|i| {
        *i.borrow_mut() = Some(Island {
            hwnd,
            shown: notch,
            from: notch,
            to: notch,
            started: 0,
            animating: false,
            open: None,
            hovering: false,
            peek: false,
            entered: false,
            hover_open: false,
            hidden_for_fullscreen: false,
            mood: None,
            moving: false,
            clipped: None,
        })
    });
    unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
    update();
}

/// What the collapsed wings show, from the latest snapshot.
struct Wings {
    shown: Vec<(String, State)>,
    extra: usize,
    attention: usize,
    sessions: bool,
    mood: model::Mood,
}

fn wings() -> Wings {
    super::app::with(|a| {
        let snap = &a.snapshot;
        let visible = !snap.paused;
        let sessions: Vec<&model::Session> = if visible { snap.sessions.iter().collect() } else { vec![] };
        let mut shown: Vec<(String, State)> = vec![];
        for pass in [0, 1, 2] {
            for s in &sessions {
                let take = match pass {
                    0 => s.state == State::Finished,
                    1 => s.state == State::Working,
                    _ => s.state != State::Finished && s.state != State::Working,
                };
                if take && shown.len() < MAX_DOTS {
                    shown.push((s.agent.clone(), s.state));
                }
            }
        }
        let composing = matches!(a.screen, super::app::Screen::Compose | super::app::Screen::Chat(_));
        Wings {
            extra: sessions.len().saturating_sub(shown.len()),
            shown,
            attention: if visible { snap.needs_you() } else { 0 },
            sessions: !sessions.is_empty(),
            mood: model::mood(snap, composing && super::panel::visible()),
        }
    })
    .unwrap_or(Wings { shown: vec![], extra: 0, attention: 0, sessions: false, mood: model::Mood::Resting })
}

fn count_width(n: usize) -> f32 {
    n.to_string().len() as f32 * 7.0 + 1.0
}

fn sprite_on() -> bool {
    super::settings::flag("sprite", true)
}

/// The collapsed silhouette for these wings, in screen pixels.
fn collapsed(w: &Wings, s: f32) -> Shape {
    let m = monitor();
    let mid = (m.left + m.right) as f32 / 2.0;
    let notch_l = mid - NOTCH_W * s / 2.0;
    let notch_r = mid + NOTCH_W * s / 2.0;
    let mut right = 0.0;
    if !w.shown.is_empty() {
        let n = w.shown.len() as f32;
        right = PAD * 2.0 + n * DOT + (n - 1.0) * GAP;
        if w.extra > 0 {
            right += GAP + 7.0 + count_width(w.extra);
        }
    }
    let pocket = if sprite_on() && w.sessions { POCKET } else { 0.0 };
    let left = pocket + if w.attention > 0 { (if pocket > 0.0 { 0.0 } else { PAD }) + DOT + 4.0 + count_width(w.attention) + PAD } else { 0.0 };
    Shape { l: notch_l - left * s, r: notch_r + right * s, bottom: m.top as f32 + BAND * s, radius: (BAND * s / 3.0).min(10.0 * s) }
}

/// Where the open panel goes: centred under the notch, its top on the display's top edge.
pub fn panel_rect(width: i32, height: i32) -> RECT {
    let m = monitor();
    let mid = (m.left + m.right) / 2;
    RECT { left: mid - width / 2, top: m.top, right: mid - width / 2 + width, bottom: m.top + height }
}

/// The panel opened (`Some`, its rect) or closed (`None`). `activate`: it was clicked or summoned, so it
/// stays until dismissed; otherwise it's a peek that closes when the pointer leaves.
pub fn opened(rect: Option<RECT>, activate: bool) {
    let was_open = with(|i| i.open.is_some()).unwrap_or(false);
    with(|i| {
        i.open = rect;
        if rect.is_none() {
            i.clipped = None;
            i.peek = false;
            i.entered = false;
        } else if !was_open {
            i.peek = !activate;
            i.entered = i.hover_open;
        } else if activate {
            i.peek = false;
        }
        i.hover_open = false;
        let h = i.hwnd;
        unsafe {
            if i.peek {
                SetTimer(h, TIMER_PEEK, 150, None);
            } else {
                KillTimer(h, TIMER_PEEK);
            }
        }
    });
    update();
}

/// The panel took focus (a click inside it): it is pinned open now.
pub fn pinned() {
    with(|i| {
        i.peek = false;
        unsafe { KillTimer(i.hwnd, TIMER_PEEK) };
    });
}

/// Recompute the silhouette from the snapshot and the panel, and move toward it.
pub fn update() {
    let Some(h) = with(|i| i.hwnd) else { return };
    let s = scale(h);
    let w = wings();
    if with(|i| i.mood.replace(w.mood)).flatten().is_some_and(|m| m != w.mood) {
        gdip::blink();
    }
    let open = with(|i| i.open).flatten();
    let target = match open {
        Some(r) => Shape { l: r.left as f32, r: r.right as f32, bottom: r.bottom as f32, radius: ISLAND_RADIUS * s },
        None => collapsed(&w, s),
    };
    let animate = !reduce_motion();
    let start = with(|i| {
        if i.to == target {
            return false;
        }
        i.to = target;
        if animate {
            i.from = i.shown;
            i.started = unsafe { GetTickCount() };
            i.animating = true;
            true
        } else {
            i.shown = target;
            i.animating = false;
            false
        }
    })
    .unwrap_or(false);
    if start {
        unsafe { SetTimer(h, TIMER_ANIM, 15, None) };
    }
    draw();
    motion();
}

/// Whether anything on screen moves: a working glyph on the collapsed island or in the open panel, or a
/// blink. Nothing moves with animations off.
fn moves() -> bool {
    if gdip::reduced() {
        return false;
    }
    let (open, hidden) = with(|i| (i.open.is_some(), i.hidden_for_fullscreen)).unwrap_or((false, false));
    if hidden && !open {
        return false;
    }
    let working = if open { super::panel::breathing() } else { wings().shown.iter().any(|(_, s)| *s == model::State::Working) };
    working || gdip::blinking()
}

/// Start or stop the motion timer to match what's on screen.
pub fn motion() {
    let want = moves();
    let Some((h, was)) = with(|i| (i.hwnd, std::mem::replace(&mut i.moving, want))) else { return };
    if want && !was {
        unsafe { SetTimer(h, TIMER_MOTION, MOTION_MS, None) };
    } else if !want && was {
        unsafe { KillTimer(h, TIMER_MOTION) };
    }
}

fn motion_tick() {
    let (open, animating) = with(|i| (i.open.is_some(), i.animating)).unwrap_or((false, false));
    if open {
        super::panel::breathe();
    } else if !animating {
        draw();
    }
    motion();
}

fn reduce_motion() -> bool {
    let mut on: i32 = 1;
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&mut on as *mut i32).cast(), 0) };
    on == 0
}

fn step() {
    let done = with(|i| {
        let t = (unsafe { GetTickCount() }.wrapping_sub(i.started) as f32 / DURATION as f32).min(1.0);
        // Ease-out-quint, as `Motion.navigation`'s curve.
        let e = 1.0 - (1.0 - t).powi(5);
        i.shown = Shape::lerp(i.from, i.to, e);
        if t >= 1.0 {
            i.shown = i.to;
            i.animating = false;
        }
        !i.animating
    })
    .unwrap_or(true);
    if done {
        unsafe { KillTimer(hwnd(), TIMER_ANIM) };
    }
    draw();
}

/// The silhouette's outline, offset by (ox, oy), inset by `inset` pixels on every side but the top.
fn outline(shape: Shape, top: f32, ox: f32, oy: f32, ear: f32, inset: f32) -> Path {
    let l = shape.l - ox + inset;
    let r = shape.r - ox - inset;
    let top = top - oy;
    let bottom = shape.bottom - oy - inset;
    let radius = shape.radius.min((r - l) / 2.0).min((bottom - top) / 2.0).max(0.0);
    let ear = ear.min((bottom - top) / 2.0);
    let mut p = Path::new();
    p.move_to(0.0, 0.0);
    p.quad((l - ear, top), (l, top), (l, top + ear));
    p.line((l, top + ear), (l, bottom - radius));
    p.quad((l, bottom - radius), (l, bottom), (l + radius, bottom));
    p.line((l + radius, bottom), (r - radius, bottom));
    p.quad((r - radius, bottom), (r, bottom), (r, bottom - radius));
    p.line((r, bottom - radius), (r, top + ear));
    p.quad((r, top + ear), (r, top), (r + ear, top));
    p.line((r + ear, top), (l - ear, top));
    p.close();
    p
}

fn draw() {
    let Some((h, shape, animating, open, hidden)) = with(|i| (i.hwnd, i.shown, i.animating, i.open, i.hidden_for_fullscreen)) else { return };
    let s = scale(h);
    let m = monitor();
    let top = m.top as f32;
    let ear = EAR * s;
    let x0 = (shape.l - ear).floor() as i32 - 1;
    let x1 = (shape.r + ear).ceil() as i32 + 1;
    let y1 = shape.bottom.ceil() as i32 + 1;
    let (w, ht) = ((x1 - x0).max(1), (y1 - m.top).max(1));
    // The panel clips to the same silhouette, one pixel inside it, so its square edges never show.
    if let Some(r) = open {
        let key = (shape, (r.left, r.top, r.right, r.bottom));
        if with(|i| i.clipped.replace(key) != Some(key)).unwrap_or(true) {
            super::panel::clip(shape_region(shape, top, r.left as f32, r.top as f32, s));
        }
    }
    if hidden && open.is_none() && !animating {
        unsafe { ShowWindow(h, SW_HIDE) };
        return;
    }
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        let mem = CreateCompatibleDC(screen);
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -ht;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let dib = CreateDIBSection(mem, &bi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        if dib.is_null() {
            DeleteDC(mem);
            ReleaseDC(std::ptr::null_mut(), screen);
            return;
        }
        let old = SelectObject(mem, dib);
        let ox = x0 as f32;
        let oy = top;
        let mut texts: Vec<(RECT, String, COLORREF)> = vec![];
        {
            let c = Canvas::pixels(w, ht, bits.cast());
            c.fill(&outline(shape, top, ox, oy, ear, 0.0), gdip::argb(color::PANEL, 255));
            if open.is_none() && !animating {
                texts = wings_content(&c, shape, ox, oy, s);
            }
        }
        // Counts are GDI text (crisp ClearType); GDI leaves alpha at zero, and they sit on opaque black.
        if !texts.is_empty() {
            let font = super::util::font(h, super::util::Font::SmallStrong);
            for (r, t, col) in &texts {
                super::util::text(mem, t, r, font, *col, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
                let px = bits.cast::<u32>();
                for y in r.top.max(0)..r.bottom.min(ht) {
                    for x in r.left.max(0)..r.right.min(w) {
                        let p = px.add((y * w + x) as usize);
                        *p |= 0xFF00_0000;
                    }
                }
            }
        }
        let pos = POINT { x: x0, y: m.top };
        let size = SIZE { cx: w, cy: ht };
        let src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        UpdateLayeredWindow(h, screen, &pos, &size, mem, &src, 0, &blend, ULW_ALPHA);
        SelectObject(mem, old);
        DeleteObject(dib);
        DeleteDC(mem);
        ReleaseDC(std::ptr::null_mut(), screen);
        if IsWindowVisible(h) == 0 {
            ShowWindow(h, SW_SHOWNOACTIVATE);
        }
        SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

/// Mote, the amber count and the session glyphs; returns the counts to draw as text.
fn wings_content(c: &Canvas, shape: Shape, ox: f32, oy: f32, s: f32) -> Vec<(RECT, String, COLORREF)> {
    let w = wings();
    let band = BAND * s;
    let cy = band / 2.0;
    let m = monitor();
    let mid = (m.left + m.right) as f32 / 2.0 - ox;
    let notch_r = mid + NOTCH_W * s / 2.0;
    let cl = shape.l - ox;
    let pocket = if sprite_on() && w.sessions { POCKET } else { 0.0 };
    let mut texts = vec![];
    if pocket > 0.0 {
        let size = ((BAND - 6.0) / 24.0).min(1.0) * 20.0 * s;
        gdip::mote(c, cl + pocket * s / 2.0, cy + 0.5 * s, size, w.mood, false);
    }
    let dot = DOT * s;
    if w.attention > 0 {
        let ax = cl + (if pocket > 0.0 { pocket } else { PAD }) * s;
        c.ellipse(ax, cy - dot / 2.0, dot, dot, gdip::argb(color::AMBER, 255));
        let tx = (ax + dot + 4.0 * s) as i32;
        texts.push((RECT { left: tx, top: (cy - 8.0 * s) as i32, right: tx + (count_width(w.attention) * s + 4.0 * s) as i32, bottom: (cy + 8.0 * s) as i32 }, w.attention.to_string(), color::AMBER));
    }
    let mut x = notch_r + PAD * s;
    for (agent, state) in &w.shown {
        gdip::glyph(c, agent, *state, x, cy - dot / 2.0, dot);
        x += dot + GAP * s;
    }
    if w.extra > 0 {
        let tx = (x + 1.0 * s) as i32;
        texts.push((RECT { left: tx, top: (cy - 8.0 * s) as i32, right: tx + (count_width(w.extra) * s + 12.0 * s) as i32, bottom: (cy + 8.0 * s) as i32 }, format!("+{}", w.extra), color::SECONDARY));
    }
    let _ = oy;
    texts
}

/// The silhouette as a GDI region in the panel's client coordinates, one pixel inside its edge.
fn shape_region(shape: Shape, top: f32, px: f32, py: f32, s: f32) -> HRGN {
    let inset = s.max(1.0).round() as i32;
    let l = (shape.l - px).round() as i32 + inset;
    let r = (shape.r - px).round() as i32 - inset;
    let b = (shape.bottom - py).round() as i32 - inset;
    let t = (top - py).round() as i32;
    let d = ((shape.radius * 2.0).round() as i32).max(1);
    unsafe {
        // The rounded rect runs above the top edge, so only its bottom corners round.
        let body = CreateRoundRectRgn(l, t - d, r + 1, b + 1, d, d);
        let cut = CreateRectRgn(l, t, r + 1, b + 1);
        CombineRgn(body, body, cut, RGN_AND);
        DeleteObject(cut);
        body
    }
}

/// Where Mote sits while the panel is open: the left shoulder of the top band, beside the notch.
pub fn draw_open_mote(dc: HDC, panel_hwnd: HWND) {
    if !sprite_on() {
        return;
    }
    let s = scale(panel_hwnd);
    let w = wings();
    let c = Canvas::hdc(dc);
    let size = ((BAND - 6.0) / 24.0).min(1.0) * 20.0 * s;
    gdip::mote(&c, POCKET * s / 2.0 + 6.0 * s, BAND * s / 2.0 + 0.5 * s, size, w.mood, true);
}

/// The foreground window changed: step aside for a full-screen app on this display, as macOS keeps the
/// notch dark under a full-screen video.
pub fn foreground(fg: HWND) {
    let m = monitor();
    let mut r: RECT = unsafe { std::mem::zeroed() };
    let full = !fg.is_null() && unsafe { GetWindowRect(fg, &mut r) } != 0 && r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom && !is_shell(fg);
    let changed = with(|i| {
        let c = i.hidden_for_fullscreen != full;
        i.hidden_for_fullscreen = full;
        c
    })
    .unwrap_or(false);
    if changed {
        draw();
        motion();
    }
}

fn is_shell(h: HWND) -> bool {
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(h, buf.as_mut_ptr(), buf.len() as i32) };
    let class = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
    matches!(class.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd") || h == super::panel::hwnd() || h == hwnd()
}

fn cursor_in(r: RECT) -> bool {
    let mut p = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut p) };
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

fn island_rect() -> RECT {
    let mut r: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetWindowRect(hwnd(), &mut r) };
    r
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEMOVE => {
            let first = with(|i| !std::mem::replace(&mut i.hovering, true)).unwrap_or(false);
            if first {
                let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                unsafe {
                    TrackMouseEvent(&mut t);
                    // Hover intent, as macOS: long enough that crossing the top edge doesn't open it.
                    SetTimer(hwnd, TIMER_HOVER, 100, None);
                }
            }
            0
        }
        WM_MOUSELEAVE => {
            with(|i| i.hovering = false);
            unsafe { KillTimer(hwnd, TIMER_HOVER) };
            0
        }
        WM_LBUTTONDOWN => {
            // A click opens it at once and pins it; on the open island's band it closes.
            if super::panel::visible() {
                super::panel::hide();
            } else {
                super::summon();
            }
            0
        }
        WM_RBUTTONDOWN => {
            unsafe { KillTimer(hwnd, TIMER_HOVER) };
            0
        }
        WM_RBUTTONUP => {
            // The menu runs its own loop, where the hover timer would still fire and open the panel over it.
            unsafe { KillTimer(hwnd, TIMER_HOVER) };
            super::menu();
            0
        }
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_TIMER => {
            match wparam {
                TIMER_HOVER => {
                    unsafe { KillTimer(hwnd, TIMER_HOVER) };
                    let hovering = with(|i| i.hovering).unwrap_or(false);
                    if hovering && !super::panel::visible() && super::settings::flag("setupDone", false) {
                        with(|i| i.hover_open = true);
                        super::panel::show(false);
                    }
                }
                TIMER_ANIM => step(),
                TIMER_MOTION => motion_tick(),
                TIMER_PEEK => {
                    let open = with(|i| i.open).flatten();
                    if let Some(r) = open {
                        let inside = cursor_in(r) || cursor_in(island_rect());
                        let leave = with(|i| {
                            if inside {
                                i.entered = true;
                            }
                            i.peek && i.entered && !inside
                        })
                        .unwrap_or(false);
                        if leave && !super::screens::keeps_open() {
                            super::panel::hide();
                        }
                    }
                }
                _ => {}
            }
            0
        }
        WM_DPICHANGED | WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
            with(|i| i.to = Shape { l: 0.0, r: 0.0, bottom: 0.0, radius: 0.0 });
            if super::panel::visible() {
                super::panel::relayout();
            }
            update();
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
