//! Event-driven Win32 tray host. The panel and core connection are not implemented yet.
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering};

type Handle = *mut c_void;
const WM_DESTROY: u32 = 2;
const WM_CONTEXTMENU: u16 = 0x7b;
const NIN_SELECT: u16 = 0x400;
const NIN_KEYSELECT: u16 = 0x401;
const WM_TRAY: u32 = 0x8001;
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

#[repr(C)]
struct Point { x: i32, y: i32 }
#[repr(C)]
struct Rect { left: i32, top: i32, right: i32, bottom: i32 }
#[repr(C)]
struct IconIdentifier { size: u32, window: Handle, id: u32, guid: [u8; 16] }
#[repr(C)]
struct Message { window: Handle, message: u32, wparam: usize, lparam: isize, time: u32, point: Point, private: u32 }
#[repr(C)]
struct WindowClass {
    style: u32, procedure: Option<unsafe extern "system" fn(Handle, u32, usize, isize) -> isize>,
    class_extra: i32, window_extra: i32, instance: Handle, icon: Handle, cursor: Handle,
    background: Handle, menu_name: *const u16, class_name: *const u16,
}
#[repr(C)]
struct NotifyIcon {
    size: u32, window: Handle, id: u32, flags: u32, callback: u32, icon: Handle,
    tip: [u16; 128], state: u32, state_mask: u32, info: [u16; 256], version: u32,
    info_title: [u16; 64], info_flags: u32, guid: [u8; 16], balloon_icon: Handle,
}

#[link(name = "kernel32")]
unsafe extern "system" { fn GetModuleHandleW(name: *const u16) -> Handle; }
#[link(name = "shell32")]
unsafe extern "system" {
    fn Shell_NotifyIconW(message: u32, data: *mut NotifyIcon) -> i32;
    fn Shell_NotifyIconGetRect(identifier: *const IconIdentifier, rect: *mut Rect) -> i32;
}
#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterClassW(class: *const WindowClass) -> u16;
    fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, width: i32, height: i32, parent: Handle, menu: Handle, instance: Handle, param: Handle) -> Handle;
    fn DefWindowProcW(window: Handle, message: u32, wparam: usize, lparam: isize) -> isize;
    fn DestroyWindow(window: Handle) -> i32;
    fn GetMessageW(message: *mut Message, window: Handle, min: u32, max: u32) -> i32;
    fn TranslateMessage(message: *const Message) -> i32;
    fn DispatchMessageW(message: *const Message) -> isize;
    fn PostQuitMessage(code: i32);
    fn PostMessageW(window: Handle, message: u32, wparam: usize, lparam: isize) -> i32;
    fn RegisterWindowMessageW(text: *const u16) -> u32;
    fn LoadIconW(instance: Handle, name: *const u16) -> Handle;
    fn MessageBoxW(window: Handle, text: *const u16, caption: *const u16, kind: u32) -> i32;
    fn CreatePopupMenu() -> Handle;
    fn AppendMenuW(menu: Handle, flags: u32, id: usize, text: *const u16) -> i32;
    fn DestroyMenu(menu: Handle) -> i32;
    fn GetCursorPos(point: *mut Point) -> i32;
    fn SetForegroundWindow(window: Handle) -> i32;
    fn TrackPopupMenu(menu: Handle, flags: u32, x: i32, y: i32, reserved: i32, window: Handle, rect: Handle) -> u32;
}

fn wide(text: &str) -> Vec<u16> { text.encode_utf16().chain(Some(0)).collect() }

pub fn error(text: &str) {
    unsafe { MessageBoxW(null_mut(), wide(text).as_ptr(), wide("Agent Island").as_ptr(), 0x10); }
}

fn icon(window: Handle, action: u32) -> bool {
    let mut data: NotifyIcon = unsafe { zeroed() };
    data.size = size_of::<NotifyIcon>() as u32;
    data.window = window;
    data.id = 1;
    data.flags = 1 | 2 | 4 | 0x80; // NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP
    data.callback = WM_TRAY;
    data.icon = unsafe { LoadIconW(null_mut(), 32512usize as *const u16) }; // IDI_APPLICATION
    for (dst, src) in data.tip.iter_mut().zip("Agent Island".encode_utf16()) { *dst = src; }
    if unsafe { Shell_NotifyIconW(action, &mut data) } == 0 { return false; }
    if action == 0 {
        data.version = 4; // NOTIFYICON_VERSION_4 enables keyboard activation and context-menu events.
        if unsafe { Shell_NotifyIconW(4, &mut data) } == 0 { // NIM_SETVERSION
            unsafe { Shell_NotifyIconW(2, &mut data); }
            return false;
        }
    }
    true
}

fn menu_anchor(window: Handle) -> Point {
    let identifier = IconIdentifier { size: size_of::<IconIdentifier>() as u32, window, id: 1, guid: [0; 16] };
    let mut rect = Rect { left: 0, top: 0, right: 0, bottom: 0 };
    if unsafe { Shell_NotifyIconGetRect(&identifier, &mut rect) } >= 0 {
        return Point { x: rect.left, y: rect.bottom };
    }
    let mut point = Point { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut point); }
    point
}

unsafe extern "system" fn window_proc(window: Handle, message: u32, wparam: usize, lparam: isize) -> isize {
    if message == TASKBAR_CREATED.load(Ordering::Relaxed) && message != 0 {
        icon(window, 0); // NIM_ADD after Explorer restarts
        return 0;
    }
    if message == WM_TRAY {
        let event = lparam as u16; // The notification is the low word in version 4.
        if event == NIN_SELECT || event == NIN_KEYSELECT {
            unsafe { MessageBoxW(window, wide("Windows support is still in development.").as_ptr(), wide("Agent Island").as_ptr(), 0); }
        } else if event == WM_CONTEXTMENU {
            unsafe {
                let menu = CreatePopupMenu();
                if !menu.is_null() {
                    AppendMenuW(menu, 0, 1, wide("Quit").as_ptr());
                    let point = menu_anchor(window);
                    SetForegroundWindow(window);
                    let selected = TrackPopupMenu(menu, 0x0100 | 0x0002, point.x, point.y, 0, window, null_mut());
                    DestroyMenu(menu);
                    PostMessageW(window, 0, 0, 0); // WM_NULL lets the next tray menu dismiss normally.
                    if selected == 1 { DestroyWindow(window); }
                }
            }
        }
        return 0;
    }
    if message == WM_DESTROY {
        icon(window, 2); // NIM_DELETE
        unsafe { PostQuitMessage(0); }
        return 0;
    }
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

pub fn run() -> Result<(), String> {
    let class_name = wide("AgentIslandTrayHost");
    let instance = unsafe { GetModuleHandleW(null()) };
    if instance.is_null() { return Err(std::io::Error::last_os_error().to_string()); }
    let class = WindowClass { style: 0, procedure: Some(window_proc), class_extra: 0, window_extra: 0,
        instance, icon: null_mut(), cursor: null_mut(), background: null_mut(), menu_name: null(), class_name: class_name.as_ptr() };
    if unsafe { RegisterClassW(&class) } == 0 { return Err(std::io::Error::last_os_error().to_string()); }
    TASKBAR_CREATED.store(unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) }, Ordering::Relaxed);
    let window = unsafe { CreateWindowExW(0, class_name.as_ptr(), class_name.as_ptr(), 0, 0, 0, 0, 0, null_mut(), null_mut(), instance, null_mut()) };
    if window.is_null() { return Err(std::io::Error::last_os_error().to_string()); }
    if !icon(window, 0) {
        unsafe { DestroyWindow(window); }
        return Err("Could not add the Agent Island tray icon.".into());
    }
    let mut message: Message = unsafe { zeroed() };
    loop {
        match unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } {
            -1 => return Err(std::io::Error::last_os_error().to_string()),
            0 => return Ok(()),
            _ => unsafe { TranslateMessage(&message); DispatchMessageW(&message); },
        }
    }
}
