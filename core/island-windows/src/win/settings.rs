//! Settings in `HKCU\Software\AgentIsland`, under the same names the macOS app keeps in UserDefaults, and
//! launch at login through the `HKCU\...\Run` value.
use super::util::{from_wide, wide};
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::*;

const KEY: &str = "Software\\AgentIsland";
const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "Agent Island";

fn read(key: &str, name: &str) -> Option<String> {
    let (key, name) = (wide(key), wide(name));
    let mut size: u32 = 0;
    let flags = RRF_RT_REG_SZ;
    let first = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), flags, std::ptr::null_mut(), std::ptr::null_mut(), &mut size) };
    if first != ERROR_SUCCESS || size == 0 {
        return None;
    }
    let mut buf = vec![0u16; size as usize / 2 + 1];
    let mut size = (buf.len() * 2) as u32;
    let ok = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), flags, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut size) };
    (ok == ERROR_SUCCESS).then(|| from_wide(&buf))
}

fn write(key: &str, name: &str, value: Option<&str>) -> bool {
    let (key, name) = (wide(key), wide(name));
    unsafe {
        match value {
            Some(v) => {
                let v = wide(v);
                RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, v.as_ptr().cast(), (v.len() * 2) as u32) == ERROR_SUCCESS
            }
            None => {
                let r = RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr());
                r == ERROR_SUCCESS || r == windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND
            }
        }
    }
}

pub fn get(name: &str) -> Option<String> {
    read(KEY, name)
}

pub fn set(name: &str, value: &str) {
    write(KEY, name, Some(value));
}

pub fn remove(name: &str) {
    write(KEY, name, None);
}

pub fn flag(name: &str, default: bool) -> bool {
    get(name).map_or(default, |v| v == "1")
}

pub fn set_flag(name: &str, on: bool) {
    set(name, if on { "1" } else { "0" });
}

/// A JSON value kept as a string (archived sessions, titles, composer choices).
pub fn json(name: &str) -> serde_json::Value {
    get(name).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(serde_json::Value::Null)
}

pub fn set_json(name: &str, value: &serde_json::Value) {
    set(name, &value.to_string());
}

fn run_command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\"", exe.display()))
}

/// Whether the Run value starts this copy of the app (paths compared as Windows does, ignoring case).
pub fn launches_at_login() -> bool {
    read(RUN, RUN_VALUE).zip(run_command()).is_some_and(|(v, cmd)| v.eq_ignore_ascii_case(&cmd))
}

pub fn set_launch_at_login(on: bool) -> bool {
    match (on, run_command()) {
        (true, Some(cmd)) => write(RUN, RUN_VALUE, Some(&cmd)),
        (true, None) => false,
        (false, _) => write(RUN, RUN_VALUE, None),
    }
}
