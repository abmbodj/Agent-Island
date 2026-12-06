//! The VS Code / Cursor companion extension (`abmbodj.agent-island-jump`): when a session runs in an
//! editor's integrated terminal and the extension is installed, a `vscode://` or `cursor://` link tells it
//! which terminal to show, as on macOS.
pub const EXTENSION: &str = "abmbodj.agent-island-jump";

/// The URI scheme and the extensions folder (under the user profile) for an editor's executable name.
pub fn editor(exe: &str) -> Option<(&'static str, &'static str)> {
    match exe.to_ascii_lowercase().as_str() {
        "code.exe" => Some(("vscode", ".vscode\\extensions")),
        "code - insiders.exe" => Some(("vscode-insiders", ".vscode-insiders\\extensions")),
        "cursor.exe" => Some(("cursor", ".cursor\\extensions")),
        _ => None,
    }
}

/// Whether one of an extensions folder's entries is the companion extension.
pub fn installed<'a>(mut entries: impl Iterator<Item = &'a str>) -> bool {
    let prefix = format!("{EXTENSION}-");
    entries.any(|e| e.starts_with(&prefix))
}

/// The link that asks the extension to show the terminal running one of these processes.
pub fn focus_uri(scheme: &str, pids: &[i32]) -> String {
    let pids: Vec<String> = pids.iter().map(i32::to_string).collect();
    format!("{scheme}://{EXTENSION}/focus?pids={}", pids.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_editors_case_insensitively() {
        assert_eq!(editor("Code.exe"), Some(("vscode", ".vscode\\extensions")));
        assert_eq!(editor("Code - Insiders.exe"), Some(("vscode-insiders", ".vscode-insiders\\extensions")));
        assert_eq!(editor("CURSOR.EXE"), Some(("cursor", ".cursor\\extensions")));
        assert_eq!(editor("WindowsTerminal.exe"), None);
    }

    #[test]
    fn finds_the_extension_folder_by_prefix() {
        assert!(installed(["ms-python.python-1.0", "abmbodj.agent-island-jump-0.1.0"].into_iter()));
        assert!(!installed(["abmbodj.agent-island-jumpy-1.0", "other"].into_iter()));
    }

    #[test]
    fn builds_the_focus_link() {
        assert_eq!(focus_uri("vscode", &[12, 34]), "vscode://abmbodj.agent-island-jump/focus?pids=12,34");
    }
}
