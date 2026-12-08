//! The Win32 host: one instance per user, the core started in-process, a hidden window that owns the tray
//! icon, the island at the top centre of the display (the notch, as on a Mac), and its panel. Snapshots and call replies arrive on core threads and are posted to the UI thread.
// Window handles are raw pointers that Win32 validates itself; these wrappers never dereference them.
#![allow(clippy::not_unsafe_ptr_arg_deref)]
pub mod app;
pub mod cards;
pub mod chat;
pub mod fields;
pub mod folder;
pub mod footer;
pub mod handoff;
pub mod frame;
pub mod gdip;
pub mod island;
pub mod jump;
pub mod list;
pub mod panel;
pub mod pr;
pub mod rename;
pub mod screens;
pub mod settings;
pub mod setup;
pub mod sound;
pub mod tray;
pub mod util;

use crate::model::{Snapshot, light, summary};
use island_core::server::{Config, Core};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::sync::atomic::{AtomicIsize, Ordering};
use util::wide;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey};
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const HOST_CLASS: &str = "AgentIslandHost";

/// Ctrl+Alt+I, the Windows form of the Mac's Option-Command-I.
const HOTKEY: i32 = 1;
pub const WM_SNAPSHOT: u32 = WM_APP + 2;
pub const WM_REPLY: u32 = WM_APP + 3;
pub const WM_SUMMON: u32 = WM_APP + 4;

/// Taken and dropped at quit, which stops chat turns and removes the socket.
static CORE: Mutex<Option<Arc<Core>>> = Mutex::new(None);

fn core() -> Option<Arc<Core>> {
    CORE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}
static HOST: AtomicIsize = AtomicIsize::new(0);

pub fn host() -> HWND {
    HOST.load(Ordering::SeqCst) as HWND
}

/// Fire-and-forget command to the core (`answer`, `viewed`, `pause`...).
pub fn send(cmd: &Value) {
    if let Some(core) = core() {
        core.send(cmd);
    }
}

/// A core call off the UI thread; the reply comes back as `WM_REPLY` with `tag`.
pub fn call(req: Value, tag: u32) {
    std::thread::spawn(move || {
        let reply = core().map_or(Value::Null, |c| c.call(&req));
        post(WM_REPLY, tag as usize, Box::new(reply));
    });
}

/// A core call that blocks; only for setup's plan and apply, which the user waits on anyway.
pub fn call_now(req: &Value) -> Value {
    core().map_or(Value::Null, |c| c.call(req))
}

/// A worker thread's result for the UI thread, arriving as `WM_REPLY` with `tag`.
pub fn deliver(tag: u32, v: Value) {
    post(WM_REPLY, tag as usize, Box::new(v));
}

/// A core call whose reply nobody needs, made from a worker thread.
pub fn send_call(req: &Value) {
    let _ = call_now(req);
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

/// The tray icon on show; the snapshot itself lives in the app state.
#[derive(Default)]
struct Host {
    light: Option<crate::model::Light>,
    icon: HICON,
}

thread_local! {
    static STATE: std::cell::RefCell<Host> = Default::default();
}

fn refresh_tray(hwnd: HWND, re_add: bool) {
    let (l, tip) = app::with(|a| (light(&a.snapshot), summary(&a.snapshot))).unwrap_or((crate::model::Light::Off, String::new()));
    let icon = STATE.with_borrow_mut(|h| {
        let changed = h.light != Some(l) || h.icon.is_null() || re_add;
        if changed {
            if !h.icon.is_null() {
                unsafe { DestroyIcon(h.icon) };
            }
            h.icon = tray::icon(l);
            h.light = Some(l);
        }
        h.icon
    });
    // The tooltip follows every snapshot; the icon is redrawn only when the light changes.
    if re_add {
        tray::add(hwnd, icon, &tip);
    } else {
        tray::update(hwnd, icon, &tip);
    }
}

mod menu_id {
    pub const OPEN: u32 = 1;
    pub const PAUSE: u32 = 2;
    pub const LOGIN: u32 = 3;
    pub const AUTO_OPEN: u32 = 4;
    pub const CHIME_REQUEST: u32 = 5;
    pub const CHIME_DONE: u32 = 6;
    pub const SETUP: u32 = 7;
    pub const REMOVE: u32 = 8;
    pub const QUIT: u32 = 9;
}

/// The macOS settings window's switches, as checkable tray items under the same setting names.
const SWITCHES: [(u32, &str, &str); 3] = [
    (menu_id::AUTO_OPEN, "autoExpand", "Open for new requests"),
    (menu_id::CHIME_REQUEST, "chimeNeedsInput", "Sound for new requests"),
    (menu_id::CHIME_DONE, "chimeFinished", "Sound when a session finishes"),
];

fn tray_menu(hwnd: HWND) {
    let paused = app::with(|a| a.snapshot.paused).unwrap_or(false);
    let login = settings::launches_at_login();
    let mut items: Vec<tray::Item> = vec![
        (menu_id::OPEN, "Open Agent Island", false),
        (0, "", false),
        (menu_id::PAUSE, "Pause monitoring", paused),
        (menu_id::LOGIN, "Launch at login", login),
    ];
    items.extend(SWITCHES.iter().map(|(id, name, label)| (*id, *label, settings::flag(name, true))));
    items.extend([
        (0, "", false),
        (menu_id::SETUP, "Set Up Agent Island\u{2026}", false),
        (menu_id::REMOVE, "Remove Integrations\u{2026}", false),
        (0, "", false),
        (menu_id::QUIT, "Quit Agent Island", false),
    ]);
    let chosen = tray::menu(hwnd, &items);
    if let Some((_, name, _)) = SWITCHES.iter().find(|(id, ..)| *id == chosen) {
        settings::set_flag(name, !settings::flag(name, true));
        return;
    }
    match chosen {
        menu_id::OPEN => summon(),
        menu_id::SETUP => {
            settings::set_flag("setupDone", false);
            summon();
        }
        menu_id::REMOVE => setup::remove(hwnd),
        menu_id::PAUSE => send(&serde_json::json!({"type": "pause", "paused": !paused})),
        menu_id::LOGIN => {
            settings::set_launch_at_login(!login);
        }
        menu_id::QUIT => unsafe { DestroyWindow(hwnd); },
        _ => {}
    }
}

/// The tray menu, also on a right-click of the island.
pub fn menu() {
    tray_menu(host());
}

/// Open the panel from the island, the hotkey, the tray or a second launch; first-run setup comes first, once.
pub fn summon() {
    if !settings::flag("setupDone", false) {
        if setup::load() {
            app::with(|a| a.screen = app::Screen::Setup);
        } else {
            // Nothing to add (already set up, or no agent installed): don't ask again.
            settings::set_flag("setupDone", true);
        }
    }
    panel::show(true);
}

/// Ask for the chat list when it may have changed; the reply comes back tagged.
pub fn poll_chats() {
    if let Some(req) = app::with(|a| a.chat_list_request()) {
        call(req, chat::tag::CHATS);
    }
}

fn reply(tag: u32, v: Value) {
    // Calls answer `{"ok": value}` or `{"error": message}`; screens get the value, or the error object.
    let v = match v.get("ok") {
        Some(ok) => ok.clone(),
        None => v,
    };
    // The low byte is the kind of call; the rest is the chat screen's generation when it was made.
    match tag & 0xFF {
        chat::tag::CHATS => {
            if app::with(|a| a.take_chats(&v)).unwrap_or(false) && panel::visible() {
                panel::relayout();
            }
            // A handoff queued just before the panel closed shows up here: keep ticking until it launches.
            if !panel::visible() && !panel::hwnd().is_null() && screens::handoff_queued() {
                unsafe { SetTimer(panel::hwnd(), panel::TIMER_TICK, 1000, None) };
            }
        }
        t @ (pr::tag::READY | pr::tag::CREATED) => pr::reply(t, v),
        t => chat::reply(t, tag >> 8, v),
    }
}

unsafe extern "system" fn host_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();
    let taskbar_created = *TASKBAR_CREATED.get_or_init(|| unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) });
    match msg {
        WM_SNAPSHOT => {
            let json = unsafe { Box::from_raw(lparam as *mut String) };
            if let Ok(s) = serde_json::from_str::<Snapshot>(&json) {
                screens::snapshot(s);
                refresh_tray(hwnd, false);
                island::update();
            }
            0
        }
        WM_REPLY => {
            let v = unsafe { Box::from_raw(lparam as *mut Value) };
            reply(wparam as u32, *v);
            0
        }
        WM_HOTKEY if wparam as i32 == HOTKEY => {
            if panel::visible() { panel::hide() } else { summon() }
            0
        }
        WM_SUMMON => {
            summon();
            0
        }
        tray::CALLBACK => {
            // Version 4: the event is in the low word of lParam.
            match (lparam as u32) & 0xFFFF {
                WM_LBUTTONUP => {
                    if settings::flag("setupDone", false) {
                        panel::toggle();
                    } else {
                        summon();
                    }
                }
                NIN_SELECT_KEY => summon(),
                WM_CONTEXTMENU => tray_menu(hwnd),
                _ => {}
            }
            0
        }
        WM_DESTROY => {
            unsafe { UnregisterHotKey(hwnd, HOTKEY) };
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

const FIELD_KINDS: [frame::Field; 4] = [frame::Field::Search, frame::Field::Answer, frame::Field::Secret, frame::Field::Composer];

const NIN_SELECT_KEY: u32 = windows_sys::Win32::UI::Shell::NIN_SELECT | windows_sys::Win32::UI::Shell::NINF_KEY;

/// `agent-island --quit` asks a running island to quit cleanly (the installer uses it); otherwise a second
/// launch opens the first one's panel.
pub fn run() {
    let quit = std::env::args().any(|a| a == "--quit");
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, wide("Local\\AgentIsland.Instance").as_ptr()) };
    if quit || (!mutex.is_null() && unsafe { GetLastError() } == ERROR_ALREADY_EXISTS) {
        let other = unsafe { FindWindowW(wide(HOST_CLASS).as_ptr(), std::ptr::null()) };
        if !other.is_null() {
            if quit {
                unsafe { PostMessageW(other, WM_CLOSE, 0, 0) };
            } else {
                // The running island may only take the foreground if this launch, which has it, allows it.
                let mut pid = 0;
                unsafe {
                    GetWindowThreadProcessId(other, &mut pid);
                    AllowSetForegroundWindow(pid);
                    PostMessageW(other, WM_SUMMON, 0, 0);
                }
            }
        }
        return;
    }
    // The shell's folder picker needs a single-threaded COM apartment on this thread.
    unsafe { OleInitialize(std::ptr::null_mut()) };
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
    island::create();
    // Foreground changes, to release requests whose terminal you switch to; delivered through this thread's
    // message loop, with no polling.
    let hook = unsafe { SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, std::ptr::null_mut(), Some(foreground), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) };
    // Taken by another app: the tray still opens the panel.
    unsafe { RegisterHotKey(hwnd, HOTKEY, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 'I' as u32) };
    if let Err(e) = start_core() {
        let text = wide(format!("Agent Island couldn't start: {e}"));
        unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), wide("Agent Island").as_ptr(), MB_ICONERROR) };
        unsafe { DestroyWindow(hwnd) };
    } else if !settings::flag("setupDone", false) {
        summon();
    }
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
        if rename::dialog_message(&msg) {
            continue;
        }
        let panel = panel::hwnd();
        if !panel.is_null() && (msg.hwnd == panel || unsafe { IsChild(panel, msg.hwnd) } != 0) {
            if msg.message == WM_KEYDOWN && panel_key(msg.wParam as u32) {
                continue;
            }
            // Tab and Shift+Tab between the panel's controls.
            if unsafe { IsDialogMessageW(panel, &msg) } != 0 {
                continue;
            }
        }
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    // Stop the panel's chat turns now: a core call still running on another thread holds the core, so
    // dropping this reference alone might not.
    if let Some(core) = CORE.lock().unwrap_or_else(|e| e.into_inner()).take() {
        core.shutdown();
    }
    unsafe { UnhookWinEvent(hook) };
    unsafe { OleUninitialize() };
}

unsafe extern "system" fn foreground(_hook: HWINEVENTHOOK, _event: u32, hwnd: HWND, _object: i32, _child: i32, _thread: u32, _time: u32) {
    screens::foreground(hwnd);
    island::foreground(hwnd);
}

/// Enter and Esc for the whole panel, before the fields see them: Enter presses the focused button or
/// sends the focused field (Shift+Enter is a new line in the composer), Esc goes back or closes, and Ctrl+V
/// with an image on the clipboard attaches it to the message.
fn panel_key(vk: u32) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_ESCAPE, VK_RETURN, VK_SHIFT};
    let shift = unsafe { GetKeyState(VK_SHIFT as i32) } < 0;
    // An open tray in the composer takes Esc, and the command tray Up, Down, Tab and Enter.
    if !shift && chat::tray_key(vk) {
        return true;
    }
    if vk == VK_RETURN as u32 && !shift {
        if !panel::press_focused() {
            screens::enter();
        }
        return true;
    }
    if vk == VK_ESCAPE as u32 {
        screens::escape();
        return true;
    }
    let ctrl = unsafe { GetKeyState(windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_CONTROL as i32) } < 0;
    if ctrl && vk == 'V' as u32 && chat::paste_image() {
        return true;
    }
    // Select all in a text field, as macOS's Command-A; Windows' multi-line EDIT has no shortcut for it.
    if ctrl && vk == 'A' as u32 {
        let focus = unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus() };
        if FIELD_KINDS.iter().any(|f| panel::field(*f) == focus) {
            unsafe { SendMessageW(focus, 0x00B1 /* EM_SETSEL */, 0, -1isize as LPARAM) };
            return true;
        }
    }
    panel::key(vk)
}
