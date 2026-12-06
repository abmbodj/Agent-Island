//! Bring a session's terminal or editor forward: walk up from the agent's process to the first ancestor
//! that owns a visible top-level window (Windows Terminal, conhost, VS Code...) and activate it. Windows
//! has no tab API for terminals, so this reaches the window, not the tab; in VS Code and Cursor the
//! companion extension reaches the integrated terminal.
use super::util::from_wide;
use crate::editor;
use crate::model::Session;
use std::collections::HashMap;
use windows_sys::Win32::Foundation::{CloseHandle, HWND, INVALID_HANDLE_VALUE, LPARAM};
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

struct Process {
    parent: u32,
    exe: String,
}

fn processes() -> HashMap<u32, Process> {
    let mut map = HashMap::new();
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE {
        return map;
    }
    let mut e: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut ok = unsafe { Process32FirstW(snap, &mut e) } != 0;
    while ok {
        let len = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
        map.insert(e.th32ProcessID, Process { parent: e.th32ParentProcessID, exe: from_wide(&e.szExeFile[..len]) });
        ok = unsafe { Process32NextW(snap, &mut e) } != 0;
    }
    unsafe { CloseHandle(snap) };
    map
}

struct Search {
    pid: u32,
    found: HWND,
}

unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> i32 {
    let s = unsafe { &mut *(lparam as *mut Search) };
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    let top = unsafe { GetWindow(hwnd, GW_OWNER) }.is_null();
    if pid == s.pid && top && unsafe { IsWindowVisible(hwnd) } != 0 && unsafe { GetWindowTextLengthW(hwnd) } > 0 {
        s.found = hwnd;
        return 0;
    }
    1
}

fn window_of(pid: u32) -> Option<HWND> {
    let mut s = Search { pid, found: std::ptr::null_mut() };
    unsafe { EnumWindows(Some(each), &mut s as *mut Search as LPARAM) };
    (!s.found.is_null()).then_some(s.found)
}

/// The window the session's terminal or editor shows: the first ancestor of its processes that owns one.
pub fn window(session: &Session) -> Option<HWND> {
    window_and_exe(session, &processes()).map(|(hwnd, _)| hwnd)
}

fn window_and_exe(session: &Session, tree: &HashMap<u32, Process>) -> Option<(HWND, String)> {
    let starts = session.terminal.pids.iter().copied().chain(session.pid).filter(|p| *p > 0).map(|p| p as u32);
    for start in starts {
        let mut pid = start;
        for _ in 0..16 {
            if let Some(hwnd) = window_of(pid) {
                return Some((hwnd, tree.get(&pid).map(|p| p.exe.clone()).unwrap_or_default()));
            }
            match tree.get(&pid).map(|p| p.parent) {
                Some(parent) if parent != 0 && parent != pid => pid = parent,
                _ => break,
            }
        }
    }
    None
}

/// Whether a window came forward. In VS Code or Cursor with the companion extension, the extension is
/// then asked to show the session's integrated terminal.
pub fn to(session: &Session) -> bool {
    let Some((hwnd, exe)) = window_and_exe(session, &processes()) else { return false };
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd);
    }
    if let Some((scheme, folder)) = editor::editor(&exe)
        && extension_in(folder)
        && !session.terminal.pids.is_empty()
    {
        super::util::open(&editor::focus_uri(scheme, &session.terminal.pids));
    }
    true
}

fn extension_in(folder: &str) -> bool {
    let Some(home) = std::env::var_os("USERPROFILE") else { return false };
    let Ok(dir) = std::fs::read_dir(std::path::Path::new(&home).join(folder)) else { return false };
    let names: Vec<String> = dir.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    editor::installed(names.iter().map(String::as_str))
}

/// Whether the session's window is the one in front, so its own prompt can take a held request.
pub fn looking_at(session: &Session, foreground: HWND) -> bool {
    !foreground.is_null() && window(session) == Some(foreground)
}
