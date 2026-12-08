//! The panel's text controls: native EDITs for search, answers and the composer, and a read-only RichEdit
//! for transcripts and plans. Dark colors come from `WM_CTLCOLOREDIT`; RichEdit links report `island:`
//! targets, which the RTF writer also leaves as hidden text right after each link.
use super::frame::Field;
use super::util::{color, from_wide, wide};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, LoadLibraryW};
use windows_sys::Win32::UI::Controls::{EM_GETFIRSTVISIBLELINE, EM_LINESCROLL, NMHDR};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// RichEdit messages and structures (msftedit.dll), which windows-sys doesn't bind.
const EM_SETBKGNDCOLOR: u32 = WM_USER + 67;
const EM_SETEVENTMASK: u32 = WM_USER + 69;
const EM_GETTEXTRANGE: u32 = WM_USER + 75;
const EM_SETTEXTEX: u32 = WM_USER + 97;
const ENM_LINK: u32 = 0x0400_0000;
const SS_NOPREFIX: u32 = 0x80;
const EN_LINK: u32 = 0x070b;
const EN_CHANGE: u32 = 0x0300;

#[repr(C)]
struct CharRange {
    min: i32,
    max: i32,
}

#[repr(C)]
struct EnLink {
    hdr: NMHDR,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    range: CharRange,
}

#[repr(C)]
struct TextRange {
    range: CharRange,
    text: *mut u16,
}

#[repr(C)]
struct SetTextEx {
    flags: u32,
    codepage: u32,
}

fn brush() -> HBRUSH {
    static BRUSH: OnceLock<isize> = OnceLock::new();
    *BRUSH.get_or_init(|| unsafe { CreateSolidBrush(color::LIFT_BLOCK) } as isize) as HBRUSH
}

pub fn create(parent: HWND, field: Field) -> HWND {
    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    let (class, style) = match field {
        Field::Search | Field::Answer => ("EDIT", ES_AUTOHSCROLL as u32),
        Field::Secret => ("EDIT", (ES_AUTOHSCROLL | ES_PASSWORD) as u32),
        // Enter sends (the message loop takes it first); Shift+Enter starts a new line.
        // No scroll bar, as macOS's field: it scrolls with the caret and the wheel.
        Field::Composer => ("EDIT", (ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32),
        Field::Transcript => {
            static LOADED: OnceLock<()> = OnceLock::new();
            LOADED.get_or_init(|| unsafe {
                LoadLibraryW(wide("Msftedit.dll").as_ptr());
            });
            ("RICHEDIT50W", (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32 | WS_VSCROLL)
        }
    };
    let name = match field {
        Field::Search => "Search chats and projects",
        Field::Answer => "Type another answer",
        Field::Secret => "Type the secret answer",
        Field::Composer => "Message",
        Field::Transcript => "Conversation",
    };
    let h = unsafe {
        CreateWindowExW(0, wide(class).as_ptr(), std::ptr::null(), WS_CHILD | WS_TABSTOP | style, 0, 0, 0, 0, parent, std::ptr::null_mut(), instance, std::ptr::null())
    };
    // Narrator names an EDIT from the static label just before it in z-order; this one is never drawn.
    let label = unsafe {
        CreateWindowExW(0, wide("STATIC").as_ptr(), wide(name).as_ptr(), WS_CHILD | WS_VISIBLE | SS_NOPREFIX, 0, 0, 0, 0, parent, std::ptr::null_mut(), instance, std::ptr::null())
    };
    unsafe {
        SetWindowPos(label, std::ptr::null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        SetWindowPos(h, label, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        let font = super::util::font(parent, super::util::Font::Body);
        SendMessageW(h, WM_SETFONT, font as WPARAM, 1);
        if field == Field::Composer {
            COMPOSER.with(|c| c.set(h as isize));
            windows_sys::Win32::UI::Shell::SetWindowSubclass(h, Some(placeholder_proc), 1, 0);
        }
        if field == Field::Transcript {
            SendMessageW(h, EM_SETBKGNDCOLOR, 0, color::PANEL as LPARAM);
            SendMessageW(h, EM_SETEVENTMASK, 0, ENM_LINK as LPARAM);
        }
    }
    h
}

/// Replace the RichEdit's contents with an RTF document, keeping the scroll position unless `to_end`.
pub fn set_rtf(h: HWND, rtf: &str, to_end: bool) {
    let mut bytes = rtf.as_bytes().to_vec();
    bytes.push(0);
    let first = unsafe { SendMessageW(h, EM_GETFIRSTVISIBLELINE, 0, 0) };
    unsafe {
        SendMessageW(h, WM_SETREDRAW, 0, 0);
        let st = SetTextEx { flags: 0, codepage: 0 };
        SendMessageW(h, EM_SETTEXTEX, &st as *const SetTextEx as WPARAM, bytes.as_ptr() as LPARAM);
        if to_end {
            SendMessageW(h, WM_VSCROLL, SB_BOTTOM as WPARAM, 0);
        } else {
            let now = SendMessageW(h, EM_GETFIRSTVISIBLELINE, 0, 0);
            SendMessageW(h, EM_LINESCROLL, 0, first - now);
        }
        SendMessageW(h, WM_SETREDRAW, 1, 0);
        InvalidateRect(h, std::ptr::null(), 1);
    }
}

pub fn text(h: HWND) -> String {
    let n = unsafe { GetWindowTextLengthW(h) };
    let mut buf = vec![0u16; n as usize + 1];
    unsafe { GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32) };
    from_wide(&buf)
}

pub fn set_text(h: HWND, s: &str) {
    if text(h) != s {
        unsafe { SetWindowTextW(h, wide(s).as_ptr()) };
    }
}

thread_local! {
    static PLACEHOLDER: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    static COMPOSER: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

/// What the empty composer says, as macOS's placeholder ("Describe a task for Claude Code…", "Reply…").
pub fn set_placeholder(s: &str) {
    let h = COMPOSER.with(|c| c.get()) as HWND;
    let changed = PLACEHOLDER.with_borrow_mut(|p| if p != s { *p = s.to_string(); true } else { false });
    if changed && !h.is_null() {
        unsafe { InvalidateRect(h, std::ptr::null(), 1) };
    }
}

/// A multi-line EDIT has no cue banner: draw the placeholder over it while it's empty.
unsafe extern "system" fn placeholder_proc(h: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, _data: usize) -> LRESULT {
    let r = unsafe { windows_sys::Win32::UI::Shell::DefSubclassProc(h, msg, wparam, lparam) };
    if msg == WM_PAINT && unsafe { GetWindowTextLengthW(h) } == 0 {
        let text = PLACEHOLDER.with_borrow(|p| p.clone());
        if !text.is_empty() {
            unsafe {
                let dc = GetDC(h);
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(h, &mut rc);
                // The EDIT's own left margin, so the caret sits where the text starts.
                let margins = SendMessageW(h, 0x00D4 /* EM_GETMARGINS */, 0, 0) as u32;
                rc.left += (margins & 0xFFFF) as i32;
                let font = SendMessageW(h, WM_GETFONT, 0, 0) as HFONT;
                super::util::text(dc, &text, &rc, font, color::MUTED, DT_LEFT | DT_TOP | DT_SINGLELINE | DT_END_ELLIPSIS);
                ReleaseDC(h, dc);
            }
        }
    }
    r
}

/// Dark fields: ink on a lifted block.
pub fn colors(dc: HDC) -> LRESULT {
    unsafe {
        SetTextColor(dc, color::INK);
        SetBkColor(dc, color::LIFT_BLOCK);
    }
    brush() as LRESULT
}

/// `WM_COMMAND` from a control: whether it reports an edit (the panel works out which field).
pub fn changed(from: HWND, code: u32) -> bool {
    code == EN_CHANGE && !from.is_null()
}

fn range_text(h: HWND, min: i32, max: i32) -> String {
    let mut buf = vec![0u16; (max - min).max(0) as usize + 1];
    let mut tr = TextRange { range: CharRange { min, max }, text: buf.as_mut_ptr() };
    unsafe { SendMessageW(h, EM_GETTEXTRANGE, 0, &mut tr as *mut TextRange as LPARAM) };
    from_wide(&buf)
}

/// The `island:` target of a clicked link: the hidden text right after it, else the field's instruction.
fn target(h: HWND, min: i32, max: i32) -> Option<String> {
    let after = range_text(h, max, max + 80);
    let before = range_text(h, (min - 200).max(0), max);
    let pick = |s: &str, last: bool| {
        let i = if last { s.rfind("island:") } else { s.find("island:") }?;
        let rest = &s[i + 7..];
        let end = rest.find([';', '"']).unwrap_or(rest.len());
        Some(rest[..end].to_string())
    };
    pick(&after, false).or_else(|| pick(&before, true))
}

/// `WM_NOTIFY`: the `island:` target of a link click in the transcript, if that's what it is.
pub fn clicked_link(lparam: LPARAM) -> Option<String> {
    let hdr = unsafe { &*(lparam as *const NMHDR) };
    if hdr.code != EN_LINK {
        return None;
    }
    let link = unsafe { &*(lparam as *const EnLink) };
    if link.msg != WM_LBUTTONUP {
        return None;
    }
    target(hdr.hwndFrom, link.range.min, link.range.max)
}
