//! The Win32 host: one instance per user, the core started in-process, and a hidden window that owns the
//! tray icon. Snapshots arrive on core threads and are posted to the UI thread. The panel comes next.
// Window handles are raw pointers that Win32 validates itself; these wrappers never dereference them.
#![allow(clippy::not_unsafe_ptr_arg_deref)]
pub mod app;
pub mod cards;
pub mod fields;
pub mod footer;
pub mod frame;
pub mod jump;
pub mod list;
pub mod settings;
pub mod sound;
pub mod tray;
pub mod util;

use crate::model::{Light, Snapshot, light, summary};
use island_core::server::{Config, Core};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use util::wide;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const HOST_CLASS: &str = "AgentIslandHost";
pub const WM_SNAPSHOT: u32 = WM_APP + 2;

/// Taken at quit, which stops chat turns and removes the socket.
static CORE: Mutex<Option<Arc<Core>>> = Mutex::new(None);
static HOST: AtomicIsize = AtomicIsize::new(0);

fn core() -> Option<Arc<Core>> {
    CORE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn host() -> HWND {
    HOST.load(Ordering::SeqCst) as HWND
}

/// Fire-and-forget command to the core (`answer`, `viewed`, `pause`...).
pub fn send(cmd: &Value) {
    if let Some(core) = core() {
        core.send(cmd);
    }
}

fn post<T>(msg: u32, wparam: usize, payload: Box<T>) {
    let raw = Box::into_raw(payload);
    if unsafe { PostMessageW(host(), msg, wparam, raw as LPARAM) } == 0 {
        drop(unsafe { Box::from_raw(raw) });
    }
}

fn local_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("AppData\\Local")))
        .unwrap_or_default()
        .join("AgentIsland")
}

/// The core runs in this process; the hook binary ships beside the app and the core copies it into place.
fn start_core() -> Result<(), String> {
    let support = local_dir();
    let hook = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("island-hook.exe"))).filter(|p| p.exists());
    let cfg = Config {
        socket: Some(support.join("island.sock")),
        support_dir: support,
        home: std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default(),
        hook_source: hook,
    };
    let core = Core::start(cfg, Box::new(|json: String| post(WM_SNAPSHOT, 0, Box::new(json))))?;
    *CORE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(core));
    Ok(())
}

/// The latest snapshot and the tray icon on show.
#[derive(Default)]
struct Host {
    snapshot: Snapshot,
    light: Option<Light>,
    icon: HICON,
}

thread_local! {
    static STATE: std::cell::RefCell<Host> = Default::default();
}

fn refresh_tray(hwnd: HWND, re_add: bool) {
    let (icon, tip) = STATE.with_borrow_mut(|h| {
        let l = light(&h.snapshot);
        let changed = h.light != Some(l) || h.icon.is_null() || re_add;
        if changed {
            if !h.icon.is_null() {
                unsafe { DestroyIcon(h.icon) };
            }
            h.icon = tray::icon(l);
            h.light = Some(l);
        }
        (h.icon, summary(&h.snapshot))
    });
    // The tooltip follows every snapshot; the icon is redrawn only when the light changes.
    if re_add {
        tray::add(hwnd, icon, &tip);
    } else {
        tray::update(hwnd, icon, &tip);
    }
}

mod menu_id {
    pub const PAUSE: u32 = 2;
    pub const LOGIN: u32 = 3;
    pub const QUIT: u32 = 9;
}

fn tray_menu(hwnd: HWND) {
    let paused = STATE.with_borrow(|h| h.snapshot.paused);
    let login = settings::launches_at_login();
    let chosen = tray::menu(hwnd, &[
        (menu_id::PAUSE, "Pause monitoring", paused),
        (menu_id::LOGIN, "Launch at login", login),
        (0, "", false),
        (menu_id::QUIT, "Quit Agent Island", false),
    ]);
    match chosen {
        menu_id::PAUSE => send(&json!({"type": "pause", "paused": !paused})),
        menu_id::LOGIN => {
            settings::set_launch_at_login(!login);
        }
        menu_id::QUIT => unsafe {
            DestroyWindow(hwnd);
        },
        _ => {}
    }
}

unsafe extern "system" fn host_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();
    let taskbar_created = *TASKBAR_CREATED.get_or_init(|| unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) });
    match msg {
        WM_SNAPSHOT => {
            let json = unsafe { Box::from_raw(lparam as *mut String) };
            if let Ok(s) = serde_json::from_str::<Snapshot>(&json) {
                STATE.with_borrow_mut(|h| h.snapshot = s);
                refresh_tray(hwnd, false);
            }
            0
        }
        tray::CALLBACK => {
            // Version 4: the event is in the low word of lParam.
            if (lparam as u32) & 0xFFFF == WM_CONTEXTMENU {
                tray_menu(hwnd);
            }
            0
        }
        WM_DESTROY => {
            tray::remove(hwnd);
            unsafe { PostQuitMessage(0) };
            0
        }
        m if m == taskbar_created => {
            refresh_tray(hwnd, true);
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// `agent-island --quit` asks a running island to quit cleanly (the installer uses it); a second launch
/// otherwise leaves the first one running.
pub fn run() {
    let quit = std::env::args().any(|a| a == "--quit");
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, wide("Local\\AgentIsland.Instance").as_ptr()) };
    if quit || (!mutex.is_null() && unsafe { GetLastError() } == ERROR_ALREADY_EXISTS) {
        let other = unsafe { FindWindowW(wide(HOST_CLASS).as_ptr(), std::ptr::null()) };
        if quit && !other.is_null() {
            unsafe { PostMessageW(other, WM_CLOSE, 0, 0) };
        }
        return;
    }
    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    let class = wide(HOST_CLASS);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(host_proc),
        hInstance: instance,
        lpszClassName: class.as_ptr(),
        ..unsafe { std::mem::zeroed() }
    };
    unsafe { RegisterClassExW(&wc) };
    // A hidden top-level window (not message-only) so it hears TaskbarCreated when Explorer restarts.
    let hwnd = unsafe { CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), wide("Agent Island").as_ptr(), WS_POPUP, 0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), instance, std::ptr::null()) };
    if hwnd.is_null() {
        return;
    }
    HOST.store(hwnd as isize, Ordering::SeqCst);
    refresh_tray(hwnd, true);
    if let Err(e) = start_core() {
        let text = wide(format!("Agent Island couldn't start: {e}"));
        unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), wide("Agent Island").as_ptr(), MB_ICONERROR) };
        unsafe { DestroyWindow(hwnd) };
    }
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    // Stop chat turns now: another thread still holding the core would keep it from dropping.
    if let Some(core) = CORE.lock().unwrap_or_else(|e| e.into_inner()).take() {
        core.shutdown();
    }
}
