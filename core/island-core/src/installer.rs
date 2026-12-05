//! Consent-based config edits: pure text in, text out. File I/O, backups and hashes live in `install`.
use crate::jsonedit::{self, Node};
use serde_json::{json, Value};

/// How a hook command is written: POSIX `sh` on macOS. On Windows, a double-quoted native path, which
/// both Git Bash and cmd run, since Claude Code and Codex may use either there.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shell {
    Posix,
    Cmd,
}

impl Shell {
    /// Present in every command we write; how our entries are recognised on uninstall.
    pub fn marker(self) -> &'static str {
        match self {
            Shell::Posix => "/island-hook'",
            Shell::Cmd => "\\island-hook.exe\"",
        }
    }

    /// The marker as it appears inside JSON-encoded text.
    fn marker_json(self) -> String {
        let e = Value::String(self.marker().into()).to_string();
        e[1..e.len() - 1].to_string()
    }

    fn hook(self, hook: &str, arg: &str) -> String {
        match self {
            Shell::Posix => format!("{} {arg} 2>/dev/null || true", shell_quote(hook)),
            Shell::Cmd => format!("\"{hook}\" {arg}"),
        }
    }

    /// The status line that copies usage to the island, then runs the user's own. `None` when the user's
    /// command can't be passed through both Git Bash and cmd unchanged; it is then left alone.
    fn statusline(self, hook: &str, original: Option<&str>) -> Option<String> {
        match (self, original) {
            (Shell::Posix, Some(o)) => Some(format!("{} statusline -- {} 2>/dev/null || sh -c {}", shell_quote(hook), shell_quote(o), shell_quote(o))),
            (Shell::Posix, None) => Some(format!("{} statusline 2>/dev/null || true", shell_quote(hook))),
            (Shell::Cmd, None) => Some(format!("\"{hook}\" statusline")),
            (Shell::Cmd, Some(o)) => {
                let unsafe_char = o.chars().any(|c| matches!(c, '"' | '$' | '`' | '%' | '!' | '\n' | '\r'));
                (!unsafe_char && !o.contains("\\\\") && !o.ends_with('\\')).then(|| format!("\"{hook}\" statusline -- \"{o}\""))
            }
        }
    }
}

/// Our edits write `\n`; a file whose every line ends in CRLF keeps CRLF. A mixed file is left as it is.
pub fn keep_endings(original: Option<&str>, s: String) -> String {
    let all_crlf = |o: &str| o.contains("\r\n") && !o.replace("\r\n", "").contains('\n');
    if original.is_some_and(all_crlf) { s.replace("\r\n", "\n").replace('\n', "\r\n") } else { s }
}

pub const CLAUDE_EVENTS: [&str; 12] = [
    "SessionStart", "SessionEnd", "UserPromptSubmit", "PreToolUse", "PostToolUse", "PostToolUseFailure",
    "PermissionRequest", "Notification", "Stop", "StopFailure", "SubagentStart", "SubagentStop",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClaudeParts {
    pub hooks: bool,
    pub statusline: bool,
}

pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

fn claude_group(sh: Shell, hook: &str, event: &str) -> Value {
    let mut h = json!({"type": "command", "command": sh.hook(hook, "claude")});
    if event == "PermissionRequest" {
        // Approvals wait for the user; the island answers or releases the hook.
        h["timeout"] = json!(86400);
    }
    if matches!(event, "PreToolUse" | "PostToolUse" | "PostToolUseFailure" | "PermissionRequest") {
        json!({"matcher": "*", "hooks": [h]})
    } else {
        json!({"hooks": [h]})
    }
}

fn text_of<'a>(s: &'a str, n: &Node) -> &'a str {
    &s[n.start()..n.end()]
}

pub const CODEX_EVENTS: [&str; 10] = [
    "SessionStart", "SessionEnd", "UserPromptSubmit", "PreToolUse", "PostToolUse",
    "PermissionRequest", "SubagentStart", "SubagentStop", "Stop", "Interrupt",
];

fn codex_group(sh: Shell, hook: &str, event: &str) -> Value {
    let mut h = json!({"type": "command", "command": sh.hook(hook, "codex")});
    if event == "PermissionRequest" {
        h["timeout"] = json!(86400);
    }
    if matches!(event, "PreToolUse" | "PostToolUse" | "PermissionRequest") {
        json!({"matcher": "*", "hooks": [h]})
    } else {
        json!({"hooks": [h]})
    }
}

/// `~/.codex/hooks.json` with one Agent Island group per Codex event (same JSON shape as Claude's hooks).
pub fn install_codex_hooks(original: Option<&str>, hook: &str) -> Result<String, String> {
    install_codex_hooks_in(crate::platform::HOOK_SHELL, original, hook)
}

pub fn install_codex_hooks_in(sh: Shell, original: Option<&str>, hook: &str) -> Result<String, String> {
    let s = original.unwrap_or("{}\n").to_string();
    let root = jsonedit::parse(&s)?;
    if !matches!(root, Node::Obj { .. }) {
        return Err("hooks.json is not a JSON object".into());
    }
    let st = jsonedit::style(&s, &root);
    add_groups(s, sh, &CODEX_EVENTS, &st, |e| codex_group(sh, hook, e)).map(|s| keep_endings(original, s))
}

/// "PreToolUse" → "pre_tool_use" (Codex's hook state key label).
pub fn event_label(event: &str) -> String {
    let mut out = String::new();
    for (i, c) in event.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// (event label, Codex hook state key) for each of our groups: "<hooks.json>:<label>:<group>:0".
pub fn codex_trust_keys(hooks_json: &str, hooks_path: &str) -> Vec<(String, String)> {
    let Ok(v) = serde_json::from_str::<Value>(hooks_json) else { return vec![] };
    CODEX_EVENTS
        .iter()
        .filter_map(|e| {
            let marker = crate::platform::HOOK_SHELL.marker_json();
            let i = v["hooks"][e].as_array()?.iter().position(|g| g.to_string().contains(&marker))?;
            Some((event_label(e), format!("{hooks_path}:{}:{i}:0", event_label(e))))
        })
        .collect()
}

pub fn codex_config_block(entries: &[(String, String)]) -> String {
    entries.iter().map(|(k, h)| format!("\n[hooks.state.\"{k}\"]\ntrusted_hash = \"{h}\"\n")).collect()
}

pub fn append_block(config: Option<&str>, block: &str) -> String {
    let mut s = config.unwrap_or("").to_string();
    if !s.is_empty() && !s.ends_with('\n') {
        s.push_str(if s.contains("\r\n") { "\r\n" } else { "\n" });
    }
    s.push_str(block);
    s
}

/// Remove exactly the block we appended; None if it is no longer there verbatim.
pub fn remove_block(config: &str, block: &str) -> Option<String> {
    let i = config.rfind(block)?;
    Some(format!("{}{}", &config[..i], &config[i + block.len()..]))
}

fn add_groups(mut s: String, sh: Shell, events: &[&str], st: &jsonedit::Style, group: impl Fn(&str) -> Value) -> Result<String, String> {
    let marker = sh.marker_json();
    for &event in events {
        let root = jsonedit::parse(&s)?;
        let Some(hooks) = root.get("hooks") else {
            s = jsonedit::insert_member(&s, &root, 0, "hooks", &json!({}), st);
            let root = jsonedit::parse(&s)?;
            s = jsonedit::insert_member(&s, root.get("hooks").unwrap(), 1, event, &json!([group(event)]), st);
            continue;
        };
        match hooks.get(event) {
            Some(arr @ Node::Arr { .. }) => {
                if !text_of(&s, arr).contains(&marker) {
                    s = jsonedit::append_item(&s, arr, 2, &group(event), st);
                }
            }
            Some(_) => return Err(format!("hooks.{event} is not an array")),
            None => s = jsonedit::insert_member(&s, hooks, 1, event, &json!([group(event)]), st),
        }
    }
    Ok(s)
}

pub fn install_claude(original: Option<&str>, hook: &str, parts: ClaudeParts) -> Result<String, String> {
    install_claude_in(crate::platform::HOOK_SHELL, original, hook, parts)
}

pub fn install_claude_in(sh: Shell, original: Option<&str>, hook: &str, parts: ClaudeParts) -> Result<String, String> {
    let mut s = original.unwrap_or("{}\n").to_string();
    let root = jsonedit::parse(&s)?;
    if !matches!(root, Node::Obj { .. }) {
        return Err("settings.json is not a JSON object".into());
    }
    let st = jsonedit::style(&s, &root);

    if parts.hooks {
        s = add_groups(s, sh, &CLAUDE_EVENTS, &st, |e| claude_group(sh, hook, e))?;
    }
    if parts.statusline {
        let root = jsonedit::parse(&s)?;
        match root.get("statusLine") {
            None => {
                if let Some(cmd) = sh.statusline(hook, None) {
                    let v = json!({"type": "command", "command": cmd});
                    s = jsonedit::insert_member(&s, &root, 0, "statusLine", &v, &st);
                }
            }
            Some(sl) => {
                if let Some(cmd @ Node::Scalar { .. }) = sl.get("command") {
                    let current: String = serde_json::from_str(text_of(&s, cmd)).map_err(|e| e.to_string())?;
                    if !current.contains(sh.marker()) {
                        if let Some(wrapped) = sh.statusline(hook, Some(&current)) {
                            s = jsonedit::replace(&s, cmd, &Value::String(wrapped).to_string());
                        }
                    }
                }
            }
        }
    }
    Ok(keep_endings(original, s))
}

/// Remove only our entries. `original` is the pre-install file (None = we created it).
/// Returns None when the file should be deleted.
pub fn uninstall_claude(current: &str, original: Option<&str>) -> Result<Option<String>, String> {
    uninstall_claude_in(crate::platform::HOOK_SHELL, current, original)
}

pub fn uninstall_claude_in(sh: Shell, current: &str, original: Option<&str>) -> Result<Option<String>, String> {
    let marker = sh.marker_json();
    let orig_text = original.unwrap_or("{}\n");
    let orig_root = jsonedit::parse(orig_text)?;
    let orig: Value = serde_json::from_str(orig_text).map_err(|e| e.to_string())?;
    let mut s = current.to_string();

    // Our hook groups, one at a time (spans shift after each splice).
    'outer: loop {
        let root = jsonedit::parse(&s)?;
        let Some(Node::Obj { members, .. }) = root.get("hooks") else { break };
        for (event, _, arr) in members {
            if let Node::Arr { items, .. } = arr {
                if let Some(i) = items.iter().position(|it| text_of(&s, it).contains(&marker)) {
                    s = if items.len() == 1 && orig["hooks"].get(event).is_none() {
                        jsonedit::remove_child(&s, root.get("hooks").unwrap(), members.iter().position(|m| &m.0 == event).unwrap())
                    } else {
                        jsonedit::remove_child(&s, arr, i)
                    };
                    continue 'outer;
                }
            }
        }
        break;
    }
    let root = jsonedit::parse(&s)?;
    if let (Some(Node::Obj { members, .. }), None) = (root.get("hooks"), orig.get("hooks")) {
        if members.is_empty() {
            s = remove_member(&s, &root, "hooks");
        }
    }

    let root = jsonedit::parse(&s)?;
    if let Some(sl) = root.get("statusLine") {
        if text_of(&s, sl).contains(&marker) {
            s = match orig_root.get("statusLine") {
                Some(o) => jsonedit::replace(&s, sl, text_of(orig_text, o)),
                None => remove_member(&s, &root, "statusLine"),
            };
        }
    }

    if original.is_none() && serde_json::from_str::<Value>(&s).ok() == Some(json!({})) {
        return Ok(None);
    }
    Ok(Some(keep_endings(Some(current), s)))
}

fn remove_member(s: &str, obj: &Node, key: &str) -> String {
    match obj {
        Node::Obj { members, .. } => match members.iter().position(|m| m.0 == key) {
            Some(i) => jsonedit::remove_child(s, obj, i),
            None => s.to_string(),
        },
        _ => s.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\Users\me\AppData\Local\AgentIsland\bin\island-hook.exe";
    const ALL: ClaudeParts = ClaudeParts { hooks: true, statusline: true };

    #[test]
    fn windows_commands_are_a_quoted_native_path_and_uninstall_cleanly() {
        let original = "{\r\n  \"model\": \"opus\",\r\n  \"statusLine\": {\"type\": \"command\", \"command\": \"node C:\\\\tools\\\\status.js\"}\r\n}\r\n";
        let s = install_claude_in(Shell::Cmd, Some(original), EXE, ALL).unwrap();
        let v: Value = serde_json::from_str(&s).unwrap();
        assert_eq!(v["hooks"]["Stop"][0]["hooks"][0]["command"], format!("\"{EXE}\" claude"));
        assert_eq!(v["statusLine"]["command"], format!("\"{EXE}\" statusline -- \"node C:\\tools\\status.js\""));
        assert!(!s.replace("\r\n", "").contains('\n'), "every line keeps CRLF");
        assert_eq!(install_claude_in(Shell::Cmd, Some(&s), EXE, ALL).unwrap(), s, "installing twice changes nothing");
        assert_eq!(uninstall_claude_in(Shell::Cmd, &s, Some(original)).unwrap().as_deref(), Some(original));
    }

    #[test]
    fn a_status_line_that_cant_pass_both_shells_is_left_alone() {
        for o in ["echo \"$PWD\"", "echo %CD%", r"type \\server\share\s.txt", "run.cmd C:\\"] {
            let original = serde_json::json!({"statusLine": {"type": "command", "command": o}}).to_string();
            let s = install_claude_in(Shell::Cmd, Some(&original), EXE, ALL).unwrap();
            let v: Value = serde_json::from_str(&s).unwrap();
            assert_eq!(v["statusLine"]["command"], o);
        }
    }

    #[test]
    fn codex_hooks_and_config_keep_crlf() {
        let s = install_codex_hooks_in(Shell::Cmd, Some("{\r\n}\r\n"), EXE).unwrap();
        assert!(!s.replace("\r\n", "").contains('\n'));
        assert_eq!(append_block(Some("a = 1"), "\nb = 2\n"), "a = 1\n\nb = 2\n");
        let crlf = keep_endings(Some("a = 1\r\n"), "\nb = 2\n".to_string());
        assert_eq!(append_block(Some("x\r\ny"), &crlf), "x\r\ny\r\n\r\nb = 2\r\n");
        assert_eq!(remove_block(&append_block(Some("a = 1\r\n"), &crlf), &crlf).as_deref(), Some("a = 1\r\n"));
        assert_eq!(keep_endings(Some("a\r\nb\n"), "x\ny\n".into()), "x\ny\n", "a mixed file is left alone");
    }

    #[test]
    fn markers_match_their_json_form() {
        assert_eq!(Shell::Posix.marker_json(), "/island-hook'");
        assert_eq!(Shell::Cmd.marker_json(), r#"\\island-hook.exe\""#);
    }
}
