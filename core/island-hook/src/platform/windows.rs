use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};

pub fn default_socket() -> PathBuf {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("AppData\\Local")))
        .unwrap_or_default();
    local.join("AgentIsland\\island.sock")
}

/// Claude Code runs hooks from Git Bash, which provides `sh`; outside it, cmd runs the status line.
pub fn shell(line: &str) -> Command {
    let mut c = if std::env::var_os("MSYSTEM").is_some() || std::env::var_os("SHELL").is_some() {
        let mut c = Command::new("sh");
        c.arg("-c").arg(line);
        c
    } else {
        let mut c = Command::new("cmd.exe");
        c.arg("/C").raw_arg(line);
        c
    };
    use std::os::windows::process::CommandExt;
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    c
}

/// Every process's parent and name, from one snapshot.
fn processes() -> HashMap<u32, (u32, String)> {
    let mut out = HashMap::new();
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE {
        return out;
    }
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut ok = unsafe { Process32FirstW(snap, &mut entry) } != 0;
    while ok {
        let len = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
        let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
        let name = name.strip_suffix(".exe").or_else(|| name.strip_suffix(".EXE")).unwrap_or(&name).to_string();
        out.insert(entry.th32ProcessID, (entry.th32ParentProcessID, name));
        ok = unsafe { Process32NextW(snap, &mut entry) } != 0;
    }
    unsafe { CloseHandle(snap) };
    out
}

/// Our ancestors, nearest first. Windows consoles have no tty. A parent id can outlive its process and be
/// reused, so the walk stops at the first repeat.
pub fn process_chain() -> (Vec<Value>, Option<String>) {
    let table = processes();
    let mut pids = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut pid = std::process::id();
    for _ in 0..32 {
        let Some((ppid, comm)) = table.get(&pid) else { break };
        if !seen.insert(pid) {
            break;
        }
        pids.push(json!({"pid": pid, "comm": comm}));
        if *ppid == 0 {
            break;
        }
        pid = *ppid;
    }
    (pids, None)
}
