//! Rename a session: a small owned window with the title in an EDIT, Save and Cancel. An empty title
//! goes back to the agent's own.
use super::util::{from_wide, wide};
use crate::model::Key;
use std::cell::RefCell;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::COLOR_WINDOW;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::EM_SETSEL;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_ESCAPE};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "AgentIslandRename";
const SAVE: usize = 1;
const CANCEL: usize = 2;

struct Open {
    hwnd: HWND,
    edit: HWND,
    key: Key,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

pub fn open() -> bool {
    OPEN.with_borrow(|o| o.is_some())
}

fn close(save: bool) {
    let Some(o) = OPEN.with_borrow_mut(|o| o.take()) else { return };
    if save {
        let n = unsafe { GetWindowTextLengthW(o.edit) };
        let mut buf = vec![0u16; n as usize + 1];
        unsafe { GetWindowTextW(o.edit, buf.as_mut_ptr(), buf.len() as i32) };
        let title = from_wide(&buf);
        super::app::with(|a| a.rename(&o.key, &title));
    }
    unsafe { DestroyWindow(o.hwnd) };
    super::panel::show(true);
    super::panel::relayout();
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            match wparam & 0xFFFF {
                SAVE => close(true),
                CANCEL => close(false),
                _ => {}
            }
            0
        }
        WM_CLOSE => {
            close(false);
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

pub fn ask(key: &Key) {
    if open() {
        return;
    }
    let current = super::app::with(|a| {
        let project = a.snapshot.session(key).map(|s| s.project.clone()).unwrap_or_default();
        a.title(key, &project)
    })
    .unwrap_or_default();
    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    let class = wide(CLASS);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(proc),
        hInstance: instance,
        hbrBackground: (COLOR_WINDOW + 1) as usize as _,
        hCursor: unsafe { LoadCursorW(std::ptr::null_mut(), IDC_ARROW) },
        lpszClassName: class.as_ptr(),
        ..unsafe { std::mem::zeroed() }
    };
    unsafe { RegisterClassExW(&wc) };
    let owner = super::panel::hwnd();
    let px = |d: f32| super::util::px(owner, d);
    let (w, h) = (px(380.0), px(140.0));
    let mut r: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetWindowRect(owner, &mut r) };
    let hwnd = unsafe {
        CreateWindowExW(WS_EX_TOPMOST | WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT, class.as_ptr(), wide("Rename session").as_ptr(), WS_POPUP | WS_CAPTION | WS_SYSMENU,
            r.left + ((r.right - r.left) - w) / 2, r.top + px(60.0), w, h, owner, std::ptr::null_mut(), instance, std::ptr::null())
    };
    if hwnd.is_null() {
        return;
    }
    let font = super::util::font(owner, super::util::Font::Body);
    let child = |cls: &str, text: &str, style: u32, x: i32, y: i32, cw: i32, ch: i32, id: usize| unsafe {
        let c = CreateWindowExW(0, wide(cls).as_ptr(), wide(text).as_ptr(), WS_CHILD | WS_VISIBLE | style, x, y, cw, ch, hwnd, id as HMENU, instance, std::ptr::null());
        SendMessageW(c, WM_SETFONT, font as WPARAM, 1);
        c
    };
    child("STATIC", "Session title", 0, px(14.0), px(12.0), w - px(28.0), px(20.0), 0);
    let edit = child("EDIT", &current, WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32, px(14.0), px(34.0), w - px(40.0), px(26.0), 0);
    child("BUTTON", "Cancel", WS_TABSTOP | BS_PUSHBUTTON as u32, w - px(200.0), px(70.0), px(84.0), px(28.0), CANCEL);
    child("BUTTON", "Save", WS_TABSTOP | BS_DEFPUSHBUTTON as u32, w - px(108.0), px(70.0), px(84.0), px(28.0), SAVE);
    OPEN.with_borrow_mut(|o| *o = Some(Open { hwnd, edit, key: key.clone() }));
    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        SetFocus(edit);
        SendMessageW(edit, EM_SETSEL, 0, -1);
    }
}

/// Route dialog keys (Tab, Enter, Esc) to the rename window while it's open.
pub fn dialog_message(msg: &MSG) -> bool {
    let Some(hwnd) = OPEN.with_borrow(|o| o.as_ref().map(|o| o.hwnd)) else { return false };
    if msg.message == WM_KEYDOWN && msg.wParam == VK_ESCAPE as usize {
        close(false);
        return true;
    }
    unsafe { IsDialogMessageW(hwnd, msg) != 0 }
}
