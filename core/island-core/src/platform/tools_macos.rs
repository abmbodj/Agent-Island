use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub(crate) fn codex_prompt_on_stdin() -> bool { false }
pub(crate) fn claude_hook_uses_exec() -> bool { false }

pub(crate) fn installer_codex_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    vec![home.join(".local/bin"), PathBuf::from("/opt/homebrew/bin"), PathBuf::from("/usr/local/bin"),
        PathBuf::from("/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin"),
        PathBuf::from("/Applications/Codex.app/Contents/Resources/codex-cli/bin")]
}

pub(crate) fn default_dirs(home: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![PathBuf::from("/opt/homebrew/bin"), PathBuf::from("/usr/local/bin"), home.join(".local/bin")];
    dirs.extend(crate::pr::Tools::bundled());
    dirs.push(PathBuf::from("/usr/bin"));
    dirs
}

pub(crate) fn candidates(dir: &Path, name: &str) -> Vec<PathBuf> { vec![dir.join(name)] }

pub(crate) fn unique(paths: Vec<PathBuf>) -> Vec<PathBuf> { paths }

pub(crate) fn search_path(bin: &Path) -> OsString {
    let usual = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"].map(PathBuf::from);
    std::env::join_paths(bin.parent().map(Path::to_path_buf).into_iter().chain(usual)).unwrap_or_default()
}
