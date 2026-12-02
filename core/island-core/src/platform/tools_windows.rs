#[cfg(test)]
mod tests {
    use super::{candidates, search_path};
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
}
use std::ffi::OsString;
use std::path::{Path, PathBuf};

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

pub(crate) fn search_path(bin: &Path) -> OsString {
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    std::env::join_paths(bin.parent().map(Path::to_path_buf).into_iter()
        .chain(std::env::split_paths(&inherited).filter(|p| !p.as_os_str().is_empty()))).unwrap_or_default()
}
