//! Small Win32 helpers shared by the shell: wide strings, colors, fonts and DPI.
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::Foundation::{COLORREF, HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;

/// A NUL-terminated UTF-16 copy of `s`.
pub fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

pub fn from_wide(w: &[u16]) -> String {
    let end = w.iter().position(|c| *c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..end])
}

pub const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

/// The macOS palette, as sRGB bytes. Lifts are white over the panel's black.
pub mod color {
    use super::rgb;
    use windows_sys::Win32::Foundation::COLORREF;
    pub const PANEL: COLORREF = rgb(0, 0, 0);
    pub const INK: COLORREF = rgb(237, 235, 229);
    pub const SECONDARY: COLORREF = rgb(173, 170, 165);
    pub const MUTED: COLORREF = rgb(131, 128, 122);
    pub const AMBER: COLORREF = rgb(255, 179, 48);
    pub const GREEN: COLORREF = rgb(94, 220, 129);
    pub const ADDED: COLORREF = rgb(118, 199, 136);
    pub const REMOVED: COLORREF = rgb(237, 117, 110);
    pub const CLAY: COLORREF = rgb(217, 119, 87);
    pub const LIFT_INSET: COLORREF = rgb(15, 15, 15);
    pub const LIFT_BLOCK: COLORREF = rgb(20, 20, 20);
    pub const LIFT_HOVER: COLORREF = rgb(28, 28, 28);
    pub const LIFT_PRESS: COLORREF = rgb(38, 38, 38);
    /// Amber at 13% over black, for attention pills.
    pub const AMBER_WASH: COLORREF = rgb(33, 23, 6);
    pub const GREEN_WASH: COLORREF = rgb(12, 29, 17);
}

/// Device pixels for `dip` at the window's DPI.
pub fn px(hwnd: HWND, dip: f32) -> i32 {
    let dpi = if hwnd.is_null() { 96 } else { unsafe { GetDpiForWindow(hwnd) } };
    (dip * dpi.max(96) as f32 / 96.0).round() as i32
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Font {
    Body,
    Strong,
    Small,
    SmallStrong,
    Title,
    Mono,
    /// Segoe MDL2 Assets glyphs (Windows 10 and 11).
    Icon,
}

impl Font {
    fn spec(self) -> (f32, i32, &'static str) {
        match self {
            Font::Body => (12.0, FW_NORMAL as i32, "Segoe UI"),
            Font::Strong => (12.0, FW_SEMIBOLD as i32, "Segoe UI"),
            Font::Small => (11.0, FW_NORMAL as i32, "Segoe UI"),
            Font::SmallStrong => (11.0, FW_SEMIBOLD as i32, "Segoe UI"),
            Font::Title => (13.0, FW_SEMIBOLD as i32, "Segoe UI"),
            Font::Mono => (11.5, FW_NORMAL as i32, "Consolas"),
            Font::Icon => (10.0, FW_NORMAL as i32, "Segoe MDL2 Assets"),
        }
    }
}

/// Fonts made per DPI and kept for the process's life: controls may still hold a font made for the
/// monitor they were on, so none is deleted. A few per monitor scale.
#[derive(Default)]
pub struct Fonts {
    made: Vec<(u32, Font, HFONT)>,
}

impl Fonts {
    pub fn get(&mut self, hwnd: HWND, font: Font) -> HFONT {
        let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
        if let Some((_, _, f)) = self.made.iter().find(|(d, k, _)| *d == dpi && *k == font) {
            return *f;
        }
        let (size, weight, face) = font.spec();
        // Points as on macOS: a 12 pt label is 16 px at 96 DPI.
        let height = -((size * 4.0 / 3.0) * dpi as f32 / 96.0).round() as i32;
        let face = wide(face);
        let f = unsafe {
            CreateFontW(height, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, CLEARTYPE_QUALITY as u32, (DEFAULT_PITCH | FF_DONTCARE) as u32, face.as_ptr())
        };
        self.made.push((dpi, font, f));
        f
    }
}

thread_local! {
    static FONTS: std::cell::RefCell<Fonts> = std::cell::RefCell::new(Fonts::default());
}

/// A shared font for controls the panel doesn't draw itself.
pub fn font(hwnd: HWND, f: Font) -> HFONT {
    FONTS.with_borrow_mut(|fonts| fonts.get(hwnd, f))
}

pub fn fill(dc: HDC, r: &RECT, c: COLORREF) {
    unsafe {
        let b = CreateSolidBrush(c);
        FillRect(dc, r, b);
        DeleteObject(b);
    }
}

pub fn round_fill(dc: HDC, r: &RECT, c: COLORREF, radius: i32) {
    unsafe {
        let b = CreateSolidBrush(c);
        let p = CreatePen(PS_SOLID, 1, c);
        let ob = SelectObject(dc, b);
        let op = SelectObject(dc, p);
        RoundRect(dc, r.left, r.top, r.right, r.bottom, radius * 2, radius * 2);
        SelectObject(dc, ob);
        SelectObject(dc, op);
        DeleteObject(b);
        DeleteObject(p);
    }
}

/// Draw `text` in `r` with `DrawTextW` flags; returns the height it used.
pub fn text(dc: HDC, s: &str, r: &RECT, font: HFONT, c: COLORREF, flags: u32) -> i32 {
    let w: Vec<u16> = s.encode_utf16().collect();
    let mut r = *r;
    unsafe {
        let old = SelectObject(dc, font);
        SetTextColor(dc, c);
        SetBkMode(dc, TRANSPARENT as i32);
        let h = DrawTextW(dc, w.as_ptr(), w.len() as i32, &mut r, flags | DT_NOPREFIX);
        SelectObject(dc, old);
        h
    }
}

/// The width `s` takes in `font`.
pub fn measure(dc: HDC, s: &str, font: HFONT) -> i32 {
    let w: Vec<u16> = s.encode_utf16().collect();
    let mut r = RECT { left: 0, top: 0, right: 10_000, bottom: 1000 };
    unsafe {
        let old = SelectObject(dc, font);
        DrawTextW(dc, w.as_ptr(), w.len() as i32, &mut r, DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX);
        SelectObject(dc, old);
    }
    r.right - r.left
}

/// The height `s` takes wrapped to `width`.
pub fn measure_wrapped(dc: HDC, s: &str, font: HFONT, width: i32) -> i32 {
    let w: Vec<u16> = s.encode_utf16().collect();
    let mut r = RECT { left: 0, top: 0, right: width.max(1), bottom: 0 };
    unsafe {
        let old = SelectObject(dc, font);
        DrawTextW(dc, w.as_ptr(), w.len() as i32, &mut r, DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL);
        SelectObject(dc, old);
    }
    r.bottom - r.top
}

/// Milliseconds since the Unix epoch, as the core counts.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Put `text` on the clipboard as Unicode text; false if another app holds the clipboard.
pub fn copy(owner: HWND, text: &str) -> bool {
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
    let w: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        if OpenClipboard(owner) == 0 {
            return false;
        }
        EmptyClipboard();
        let mem = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2);
        let ok = !mem.is_null() && {
            let p = GlobalLock(mem);
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(w.as_ptr(), p.cast::<u16>(), w.len());
                GlobalUnlock(mem);
            }
            // Once set, the clipboard owns the memory.
            !p.is_null() && !SetClipboardData(CF_UNICODETEXT as u32, mem).is_null()
        };
        if !ok && !mem.is_null() {
            GlobalFree(mem);
        }
        CloseClipboard();
        ok
    }
}

/// Open a URL with its registered handler (browser, editor).
pub fn open(url: &str) {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    unsafe { ShellExecuteW(std::ptr::null_mut(), wide("open").as_ptr(), wide(url).as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
}
