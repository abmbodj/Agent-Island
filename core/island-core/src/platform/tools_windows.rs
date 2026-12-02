pub(crate) fn codex_prompt_on_stdin() -> bool { true }
pub(crate) fn claude_hook_uses_exec() -> bool { true }

pub(crate) fn installer_codex_dirs() -> Vec<std::path::PathBuf> {
    let home = std::env::var_os("USERPROFILE").filter(|p| !p.is_empty()).map(std::path::PathBuf::from);
    let mut dirs = default_dirs(home.as_deref().unwrap_or_else(|| std::path::Path::new("")));
    if home.is_none() { dirs.remove(0); }
    dirs
}

#[cfg(test)]
mod tests {
    use super::{candidates, search_path, unique};
    use std::path::Path;

    #[test]
    fn windows_candidates_include_native_and_command_shims() {
        let paths = candidates(Path::new(r"C:\Program Files\Tools"), "claude");
        assert_eq!(paths[0], Path::new(r"C:\Program Files\Tools\claude.exe"));
        assert!(paths.contains(&Path::new(r"C:\Program Files\Tools\claude.cmd").to_path_buf()));
    }

    #[test]
    fn child_search_path_starts_with_the_selected_tools_directory() {
        let path = search_path(Path::new(r"C:\Program Files\Tools\claude.exe"));
        assert_eq!(std::env::split_paths(&path).next().as_deref(), Some(Path::new(r"C:\Program Files\Tools")));
    }

    #[test]
    fn repeated_paths_do_not_create_duplicate_installs() {
        let dir = std::env::temp_dir().join(format!("island-tools-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("agent.exe");
        std::fs::write(&path, b"fake").unwrap();
        assert_eq!(unique(vec![path.clone(), path.clone()]), vec![path]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn command_shim_preserves_complex_arguments() {
        use std::os::windows::ffi::OsStrExt;
        use std::process::Command;
        let dir = std::env::temp_dir().join(format!("island-shim-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("args.rs");
        let helper = dir.join("args.exe");
        std::fs::write(&source, r#"use std::os::windows::ffi::OsStrExt;
fn main() { for a in std::env::args_os().skip(1) { println!("{:?}", a.encode_wide().collect::<Vec<_>>()); } }"#).unwrap();
        assert!(Command::new("rustc").args(["--edition", "2024"]).arg(&source).arg("-o").arg(&helper).status().unwrap().success());
        let shim = dir.join("agent.cmd");
        std::fs::write(&shim, format!("@echo off\r\n\"{}\" %*\r\n", helper.display())).unwrap();
        let args = ["two words", "quoted \"value\"", "a&b", "unicode-雪", "trailing\\"];
        let output = Command::new(shim).args(args).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let expected: String = args.iter().map(|a| format!("{:?}\n", std::ffi::OsStr::new(a).encode_wide().collect::<Vec<_>>())).collect();
        assert_eq!(String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"), expected);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
use std::ffi::OsString;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CompareStringOrdinal(first: *const u16, first_len: i32, second: *const u16, second_len: i32, ignore_case: i32) -> i32;
}

pub(crate) fn default_dirs(home: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![home.join(".local").join("bin")];
    if let Some(appdata) = std::env::var_os("APPDATA").filter(|p| !p.is_empty()) {
        dirs.push(PathBuf::from(appdata).join("npm"));
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path).filter(|p| !p.as_os_str().is_empty()));
    }
    dirs
}

pub(crate) fn candidates(dir: &Path, name: &str) -> Vec<PathBuf> {
    if Path::new(name).extension().is_some() { return vec![dir.join(name)]; }
    ["exe", "cmd", "bat", "com"].into_iter().map(|extension| dir.join(format!("{name}.{extension}")))
        .chain(std::iter::once(dir.join(name))).collect()
}

pub(crate) fn unique(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen: Vec<Vec<u16>> = Vec::new();
    let mut result = Vec::new();
    for path in paths {
        let key: Vec<u16> = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone()).as_os_str().encode_wide().collect();
        let duplicate = seen.iter().any(|previous| {
            let (Ok(a), Ok(b)) = (i32::try_from(previous.len()), i32::try_from(key.len())) else { return false };
            unsafe { CompareStringOrdinal(previous.as_ptr(), a, key.as_ptr(), b, 1) == 2 } // CSTR_EQUAL
        });
        if !duplicate { seen.push(key); result.push(path); }
    }
    result
}

pub(crate) fn search_path(bin: &Path) -> OsString {
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    std::env::join_paths(bin.parent().map(Path::to_path_buf).into_iter()
        .chain(std::env::split_paths(&inherited).filter(|p| !p.as_os_str().is_empty()))).unwrap_or_default()
}
