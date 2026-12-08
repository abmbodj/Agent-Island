//! A conversation as RTF for the panel's read-only RichEdit: Markdown prose, code blocks, tool rows that
//! open and close through `island:` links, folded shell runs, subagent cards and plans. Mirrors the macOS
//! transcript's rows and copy. Pure text in, text out, so it is tested on every system.
use serde::Deserialize;
use std::collections::HashSet;
use std::fmt::Write;

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Entry {
    pub index: usize,
    pub kind: String,
    pub text: String,
    pub name: String,
    pub input: String,
    pub output: String,
    pub status: String,
    pub command: String,
    pub caption: String,
    pub images: usize,
    pub added: usize,
    pub removed: usize,
    pub task: Option<Task>,
}

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Task {
    pub title: String,
    pub agent: String,
    pub prompt: String,
    pub state: String,
    pub result: String,
}

impl Entry {
    /// A finished shell call with no delegated task: these fold into one "N commands" row.
    fn is_command(&self) -> bool {
        self.kind == "tool" && self.task.is_none() && self.status == "done" && (self.name == "Bash" || self.name == "shell")
    }
}

// Color table indexes (1-based, matching `HEADER`; ink, 1, is the document's default color).
const SECONDARY: u8 = 2;
const MUTED: u8 = 3;
const AMBER: u8 = 4;
const ADDED: u8 = 6;
const REMOVED: u8 = 7;
const CODE_BG: u8 = 8;
const USER_BG: u8 = 9;

/// Segoe UI and Consolas, then ink, secondary, muted, amber, green, diff added and removed, and two lifts
/// over the panel's black. Sizes are half-points.
const HEADER: &str = concat!(
    r"{\rtf1\ansi\ansicpg1252\deff0\uc1",
    r"{\fonttbl{\f0\fswiss Segoe UI;}{\f1\fmodern Consolas;}}",
    r"{\colortbl;\red237\green235\blue229;\red173\green170\blue165;\red131\green128\blue122;\red255\green179\blue48;",
    r"\red94\green220\blue129;\red118\green199\blue136;\red237\green117\blue110;\red38\green38\blue38;\red20\green20\blue20;}",
    r"\viewkind4\f0\fs26\cf1 "
);

/// Escape text for RTF: control characters, and everything outside ASCII as `\uN?`.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str(r"\\"),
            '{' => out.push_str(r"\{"),
            '}' => out.push_str(r"\}"),
            '\n' => out.push_str("\\line "),
            '\r' => {}
            '\t' => out.push_str("\\tab "),
            c if c.is_ascii() && !c.is_ascii_control() => out.push(c),
            c if c.is_ascii() => {}
            c => {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    let _ = write!(out, "\\u{}?", *unit as i16);
                }
            }
        }
    }
    out
}

/// Inline Markdown: **bold**, *italic* or _italic_, `code` and [text](url) (shown as its text).
pub fn inline(text: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    let mut plain = String::new();
    let flush = |plain: &mut String, out: &mut String| {
        out.push_str(&escape(plain));
        plain.clear();
    };
    let find = |from: usize, pat: &[char]| (from..chars.len()).find(|&j| chars[j..].starts_with(pat));
    while i < chars.len() {
        let rest = &chars[i..];
        if rest.starts_with(&['*', '*']) {
            if let Some(end) = find(i + 2, &['*', '*']).filter(|&e| e > i + 2) {
                flush(&mut plain, &mut out);
                let inner: String = chars[i + 2..end].iter().collect();
                let _ = write!(out, r"{{\b {}}}", inline(&inner));
                i = end + 2;
                continue;
            }
        }
        if rest[0] == '`' {
            if let Some(end) = find(i + 1, &['`']) {
                flush(&mut plain, &mut out);
                let inner: String = chars[i + 1..end].iter().collect();
                let _ = write!(out, r"{{\f1\highlight{CODE_BG} {}}}", escape(&inner));
                i = end + 1;
                continue;
            }
        }
        if (rest[0] == '*' || rest[0] == '_') && rest.len() > 1 && !rest[1].is_whitespace() {
            let mark = rest[0];
            let word_start = i == 0 || !chars[i - 1].is_alphanumeric();
            if let Some(end) = find(i + 1, &[mark]).filter(|&e| e > i + 1 && !chars[e - 1].is_whitespace()) {
                if word_start {
                    flush(&mut plain, &mut out);
                    let inner: String = chars[i + 1..end].iter().collect();
                    let _ = write!(out, r"{{\i {}}}", inline(&inner));
                    i = end + 1;
                    continue;
                }
            }
        }
        if rest[0] == '[' {
            if let Some(close) = find(i + 1, &[']', '(']) {
                if let Some(paren) = find(close + 2, &[')']) {
                    flush(&mut plain, &mut out);
                    let label: String = chars[i + 1..close].iter().collect();
                    let _ = write!(out, r"{{\ul {}}}", inline(&label));
                    i = paren + 1;
                    continue;
                }
            }
        }
        plain.push(chars[i]);
        i += 1;
    }
    flush(&mut plain, &mut out);
    out
}

#[derive(Clone, PartialEq, Debug)]
pub enum Block {
    Heading(usize, String),
    Paragraph(String),
    List(String, String),
    Quote(String),
    Code(String, String),
    Table(Vec<Vec<String>>),
}

fn cells(line: &str) -> Vec<String> {
    let t = line.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = t.strip_suffix('|').unwrap_or(t);
    t.split('|').map(|c| c.trim().to_string()).collect()
}

fn is_rule(cell: &str) -> bool {
    let c = cell.strip_prefix(':').unwrap_or(cell);
    let c = c.strip_suffix(':').unwrap_or(c);
    c.len() >= 3 && c.chars().all(|ch| ch == '-')
}

/// Block Markdown, ported from the macOS MarkdownDocument. An unclosed fence still renders as code.
pub fn blocks(source: &str) -> Vec<Block> {
    let lines: Vec<&str> = source.lines().collect();
    let mut out = vec![];
    let mut paragraph: Vec<&str> = vec![];
    let flush = |paragraph: &mut Vec<&str>, out: &mut Vec<Block>| {
        if !paragraph.is_empty() {
            out.push(Block::Paragraph(paragraph.join("\n")));
            paragraph.clear();
        }
    };
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let t = line.trim();
        if t.starts_with("```") || t.starts_with("~~~") {
            flush(&mut paragraph, &mut out);
            let fence = &t[..3];
            let language = t[3..].trim().to_string();
            let mut body = vec![];
            i += 1;
            while i < lines.len() && !lines[i].trim().starts_with(fence) {
                body.push(lines[i]);
                i += 1;
            }
            out.push(Block::Code(language, body.join("\n")));
        } else if i + 1 < lines.len() && t.contains('|') && cells(lines[i + 1]).iter().all(|c| is_rule(c)) {
            flush(&mut paragraph, &mut out);
            let mut rows = vec![cells(t)];
            i += 2;
            while i < lines.len() && lines[i].contains('|') {
                rows.push(cells(lines[i]));
                i += 1;
            }
            out.push(Block::Table(rows));
            continue;
        } else if t.is_empty() {
            flush(&mut paragraph, &mut out);
        } else if let Some(level) = t.find(' ').filter(|&n| n <= 6 && t[..n].chars().all(|c| c == '#') && n > 0) {
            flush(&mut paragraph, &mut out);
            out.push(Block::Heading(level, t[level + 1..].to_string()));
        } else if let Some(q) = t.strip_prefix('>') {
            flush(&mut paragraph, &mut out);
            out.push(Block::Quote(q.trim().to_string()));
        } else if let Some((marker, body)) = list_item(t) {
            flush(&mut paragraph, &mut out);
            let indent: usize = line.chars().take_while(|c| *c == ' ' || *c == '\t').map(|c| if c == '\t' { 4 } else { 1 }).sum();
            out.push(Block::List(format!("{}{marker}", " ".repeat(indent.min(24))), body));
        } else {
            paragraph.push(line);
        }
        i += 1;
    }
    flush(&mut paragraph, &mut out);
    out
}

fn list_item(t: &str) -> Option<(String, String)> {
    let (marker, body) = if let Some(rest) = t.strip_prefix(['-', '+', '*']).filter(|r| r.starts_with(' ')) {
        ("\u{2022}".to_string(), rest.trim_start())
    } else {
        let digits = t.chars().take_while(char::is_ascii_digit).count();
        let rest = &t[digits..];
        let rest = rest.strip_prefix(['.', ')']).filter(|r| digits > 0 && r.starts_with(' '))?;
        (t[..digits + 1].to_string(), rest.trim_start())
    };
    if let Some(b) = body.strip_prefix("[ ] ") {
        return Some(("\u{2610}".into(), b.into()));
    }
    if let Some(b) = body.strip_prefix("[x] ").or_else(|| body.strip_prefix("[X] ")) {
        return Some(("\u{2611}".into(), b.into()));
    }
    Some((marker, body.into()))
}

/// Markdown as RTF paragraphs.
pub fn markdown(source: &str) -> String {
    markdown_in(source, None)
}

/// Markdown as RTF; with the entry's index, each code block gets a Copy link (`copy:entry:block`).
fn markdown_in(source: &str, entry: Option<usize>) -> String {
    let mut out = String::new();
    let mut code = 0;
    for block in blocks(source) {
        match block {
            Block::Heading(level, text) => {
                let size = if level == 1 { 32 } else { 24 };
                let _ = write!(out, r"\pard\sb120\sa60{{\b\fs{size} {}}}\par ", inline(&text));
            }
            Block::Paragraph(text) => {
                let _ = write!(out, r"\pard\sa100 {}\par ", inline(&text));
            }
            Block::List(marker, text) => {
                let indent = 240 + 120 * (marker.chars().take_while(|c| *c == ' ').count() as i32 / 2);
                let _ = write!(out, r"\pard\li{indent}\fi-200\sa40 {}\tab {}\par ", escape(marker.trim_start()), inline(&text));
            }
            Block::Quote(text) => {
                let _ = write!(out, r"\pard\li200\sa100{{\cf{SECONDARY} {}}}\par ", inline(&text));
            }
            Block::Code(language, text) => {
                let copy = entry.map(|index| link(&format!("copy:{index}:{code}"), "Copy"));
                out.push_str(&code_block(&language, &text, copy.as_deref()));
                code += 1;
            }
            Block::Table(rows) => {
                for (n, row) in rows.iter().enumerate() {
                    let cells: Vec<String> = row.iter().map(|c| inline(c)).collect();
                    let body = cells.join(r"\tab ");
                    if n == 0 {
                        let _ = write!(out, r"\pard\tx2400\tx4800\tx7200{{\b {body}}}\par ");
                    } else {
                        let _ = write!(out, r"\pard\tx2400\tx4800\tx7200 {body}\par ");
                    }
                }
                out.push_str(r"\pard\sa100\par ");
            }
        }
    }
    out
}

thread_local! {
    /// The transcript's text width in twips, for right-aligned tab stops; 0 when unknown.
    static WIDTH: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

/// The transcript's text width in twips, so a code block's Copy sits at its right edge.
pub fn set_width(twips: i32) {
    WIDTH.with(|w| w.set(twips));
}

/// A code block as macOS's `CodeBlock`: the language ("code" when none) and Copy on one row, then the code.
fn code_block(language: &str, text: &str, copy: Option<&str>) -> String {
    let mut out = String::new();
    let lang = if language.is_empty() { "code" } else { language };
    let width = WIDTH.with(|w| w.get());
    match copy {
        Some(copy) if width > 0 => {
            let _ = write!(out, r"\pard\tqr\tx{width}\sa20{{\fs22\cf{SECONDARY} {}}}\tab{{\fs22 {copy}}}\par ", escape(lang));
        }
        Some(copy) => {
            let _ = write!(out, r"\pard\sa20{{\fs22\cf{SECONDARY} {}}}  {{\fs22 {copy}}}\par ", escape(lang));
        }
        None => {
            let _ = write!(out, r"\pard\sa20{{\fs22\cf{SECONDARY} {}}}\par ", escape(lang));
        }
    }
    let _ = write!(out, r"\pard\li120\sa100{{\f1\fs24\highlight{CODE_BG} {}}}\par ", escape(text));
    out
}

/// A link the panel handles. Its target also follows as hidden text, which the click handler reads back,
/// since RichEdit reports a friendly link's range but not its URL.
fn link(target: &str, label: &str) -> String {
    format!(r#"{{\field{{\*\fldinst{{HYPERLINK "island:{target}"}}}}{{\fldrslt{{\ul\cf{SECONDARY} {}}}}}}}{{\v island:{target};}}"#, escape(label))
}

fn middle_truncate(s: &str, max: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max {
        return s.into();
    }
    let half = max / 2;
    format!("{}\u{2026}{}", chars[..half].iter().collect::<String>(), chars[chars.len() - half..].iter().collect::<String>())
}

fn cap(s: &str, lines: usize) -> String {
    let all: Vec<&str> = s.lines().collect();
    if all.len() <= lines {
        return s.into();
    }
    format!("{}\n\u{2026} {} more lines", all[..lines].join("\n"), all.len() - lines)
}

/// How the transcript should look beyond its entries.
#[derive(Default)]
pub struct View {
    /// Entry indexes whose disclosure is open.
    pub open: HashSet<usize>,
    /// A held approval for this session marks a running tool "Needs approval".
    pub approval_pending: bool,
    /// Assistant text from a planning turn that a later plan covers is hidden.
    pub hidden: HashSet<usize>,
    /// How many earlier entries are not drawn ("Show earlier messages").
    pub earlier: usize,
}

fn task_state(state: &str, approval: bool) -> &'static str {
    match state {
        _ if approval => "Needs approval",
        "running" => "Running",
        "launched" => "Launched",
        "completed" => "Completed",
        "failed" => "Failed",
        "interrupted" => "Interrupted",
        _ => "Running",
    }
}

/// The whole transcript document.
pub fn transcript(entries: &[Entry], view: &View) -> String {
    let mut out = String::from(HEADER);
    if view.earlier > 0 {
        let _ = write!(out, r"\pard\qc\sa120 {}\par ", link("earlier", &format!("Show earlier messages ({} more)", view.earlier)));
    }
    let mut i = 0;
    while i < entries.len() {
        let e = &entries[i];
        if view.hidden.contains(&e.index) {
            i += 1;
            continue;
        }
        if e.is_command() {
            let run: Vec<&Entry> = entries[i..].iter().take_while(|x| x.is_command()).collect();
            if run.len() > 1 {
                let first = run[0].index;
                let opened = run.iter().any(|x| view.open.contains(&x.index));
                let label = format!("{} {} commands", if opened { "\u{25BE}" } else { "\u{25B8}" }, run.len());
                let _ = write!(out, r"\pard\sa60 {}\par ", link(&format!("toggle:{first}"), &label));
                if opened {
                    for c in &run {
                        let cmd = if c.command.is_empty() { &c.input } else { &c.command };
                        let output = if c.output.is_empty() { "No output".to_string() } else { cap(&c.output, 12) };
                        let _ = write!(out, r"\pard\li240\sa20{{\f1\fs24 $ {}}}\par ", escape(cmd));
                        let _ = write!(out, r"\pard\li240\sa80{{\f1\fs22\cf{SECONDARY} {}}}\par ", escape(&output));
                    }
                }
                i += run.len();
                continue;
            }
        }
        entry(&mut out, e, view);
        i += 1;
    }
    if let Some((label, files)) = edit_summary(entries) {
        let _ = write!(out, r"\pard\sb120\sa20{{\b {}}}\par ", escape(&label));
        for (file, added, removed) in files {
            let _ = write!(out, r"\pard\li240\sa20{{\fs24 {}  {{\cf{ADDED} +{added}}} {{\cf{REMOVED} \u8722?{removed}}}}}\par ", escape(&file));
        }
    }
    out.push('}');
    out
}

fn entry(out: &mut String, e: &Entry, view: &View) {
    let opened = view.open.contains(&e.index);
    let arrow = if opened { "\u{25BE}" } else { "\u{25B8}" };
    match e.kind.as_str() {
        "user" => {
            let _ = write!(out, r"\pard\qr\li1120\sa20{{\highlight{USER_BG} {}}}\par ", escape(&e.text));
            if e.images > 0 {
                let _ = write!(out, r"\pard\qr\sa20{{\fs22\cf{SECONDARY} {} image{}}}\par ", e.images, if e.images == 1 { "" } else { "s" });
            }
            if !e.caption.is_empty() {
                let _ = write!(out, r"\pard\qr\sa20{{\fs22\cf{MUTED} {}}}\par ", escape(&e.caption));
            }
            out.push_str(r"\pard\sa80\par ");
        }
        "assistant" => out.push_str(&markdown_in(&e.text, Some(e.index))),
        "plan" => out.push_str(&markdown(&e.text)),
        "tool" if e.task.is_some() => {
            let t = e.task.as_ref().unwrap();
            let pending = view.approval_pending && e.status == "running";
            let title = if t.title.is_empty() { "Subagent" } else { &t.title };
            let _ = write!(out, r"\pard\sa20 {} {{\b Subagent}}  {}  {{\cf{} {}}}\par ",
                link(&format!("toggle:{}", e.index), arrow), escape(title), if pending { AMBER } else { SECONDARY }, task_state(&t.state, pending));
            if opened {
                for (label, body) in [("Agent", &t.agent), ("Task", &t.prompt)] {
                    if !body.is_empty() {
                        let _ = write!(out, r"\pard\li240\sa20{{\fs22\cf{MUTED} {label}}}\par\pard\li240\sa60 {}\par ", escape(&cap(body, 12)));
                    }
                }
                let result = if !t.result.is_empty() { cap(&t.result, 20) } else if matches!(t.state.as_str(), "running" | "launched") { "No result yet".into() } else { "No result reported".into() };
                let _ = write!(out, r"\pard\li240\sa20{{\fs22\cf{MUTED} Result}}\par\pard\li240\sa80 {}\par ", escape(&result));
            }
            out.push_str(r"\pard\sa60\par ");
        }
        "tool" => {
            let state = match e.status.as_str() {
                "running" if view.approval_pending => format!(r"{{\cf{AMBER} Needs approval}}"),
                "running" => format!(r"{{\cf{MUTED} running\u8230?}}"),
                "error" => format!(r"{{\cf{REMOVED} Failed}}"),
                _ => String::new(),
            };
            let diff = if e.added + e.removed > 0 { format!(r"  {{\cf{ADDED} +{}}} {{\cf{REMOVED} \u8722?{}}}", e.added, e.removed) } else { String::new() };
            let _ = write!(out, r"\pard\sa40 {} {{\b {}}}  {{\cf{SECONDARY} {}}}{diff}  {state}\par ",
                link(&format!("toggle:{}", e.index), arrow), escape(&e.name), escape(&middle_truncate(&e.input, 80)));
            if opened {
                if e.input.is_empty() && e.output.is_empty() {
                    let _ = write!(out, r"\pard\li240\sa60{{\cf{MUTED} No details yet}}\par ");
                } else {
                    let input = if e.command.is_empty() { &e.input } else { &e.command };
                    let _ = write!(out, r"\pard\li240\sa20{{\fs22\cf{MUTED} Input}}\par\pard\li240\sa60{{\f1\fs24 {}}}\par ", escape(&cap(input, 30)));
                    if !e.output.is_empty() {
                        let _ = write!(out, r"\pard\li240\sa20{{\fs22\cf{MUTED} Output}}\par\pard\li240\sa80{{\f1\fs24 {}}}\par ", escape(&cap(&e.output, 30)));
                    }
                }
            }
        }
        "error" => {
            // Neutral, as on macOS: a triangle and the text in secondary, a size under the prose.
            let _ = write!(out, r"\pard\sa80{{\fs24\cf{SECONDARY} \u9888? {}}}\par ", escape(&e.text));
        }
        "notice" => {
            let _ = write!(out, r"\pard\qc\sa80{{\fs24\cf{MUTED} {}}}\par ", escape(&e.text));
        }
        _ => {
            let _ = write!(out, r"\pard\sa80 {}\par ", escape(&e.text));
        }
    }
}

/// "Edited 3 files +12 −4" from finished edit rows, with each file's counts.
pub fn edit_summary(entries: &[Entry]) -> Option<(String, Vec<(String, usize, usize)>)> {
    let mut files: Vec<(String, usize, usize)> = vec![];
    for e in entries.iter().filter(|e| e.kind == "tool" && e.status == "done" && e.added + e.removed > 0) {
        match files.iter_mut().find(|f| f.0 == e.input) {
            Some(f) => {
                f.1 += e.added;
                f.2 += e.removed;
            }
            None => files.push((e.input.clone(), e.added, e.removed)),
        }
    }
    if files.is_empty() {
        return None;
    }
    let (a, r) = files.iter().fold((0, 0), |(a, r), f| (a + f.1, r + f.2));
    let n = files.len();
    Some((format!("Edited {n} file{} +{a} \u{2212}{r}", if n == 1 { "" } else { "s" }), files))
}

/// The fenced code blocks of an assistant message, for "Copy code".
pub fn code_blocks(text: &str) -> Vec<String> {
    blocks(text).into_iter().filter_map(|b| if let Block::Code(_, body) = b { Some(body) } else { None }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(index: usize, name: &str, status: &str) -> Entry {
        Entry { index, kind: "tool".into(), name: name.into(), status: status.into(), input: "ls -la".into(), output: "a\nb".into(), ..Default::default() }
    }

    #[test]
    fn rtf_escapes_braces_backslashes_and_unicode() {
        assert_eq!(escape(r"a{b}\c"), r"a\{b\}\\c");
        assert_eq!(escape("é"), r"\u233?");
        assert_eq!(escape("😀"), r"\u-10179?\u-8704?");
        assert_eq!(escape("a\nb"), r"a\line b");
    }

    #[test]
    fn inline_markdown_becomes_rtf_groups() {
        assert_eq!(inline("a **b** c"), r"a {\b b} c");
        assert_eq!(inline("use `x{}`"), r"use {\f1\highlight8 x\{\}}");
        assert_eq!(inline("an *em* word"), r"an {\i em} word");
        assert_eq!(inline("snake_case_name"), "snake_case_name");
        assert_eq!(inline("see [docs](https://x.y)"), r"see {\ul docs}");
        assert_eq!(inline("2 * 3 * 4"), "2 * 3 * 4");
    }

    #[test]
    fn blocks_follow_the_macos_parser() {
        let b = blocks("# Title\n\npara\nmore\n- one\n  - [ ] two\n1. three\n> quote\n```rs\nfn x() {}\n```\n| a | b |\n|---|:---:|\n| 1 | 2 |");
        assert_eq!(b[0], Block::Heading(1, "Title".into()));
        assert_eq!(b[1], Block::Paragraph("para\nmore".into()));
        assert_eq!(b[2], Block::List("\u{2022}".into(), "one".into()));
        assert_eq!(b[3], Block::List("  \u{2610}".into(), "two".into()));
        assert_eq!(b[4], Block::List("1.".into(), "three".into()));
        assert_eq!(b[5], Block::Quote("quote".into()));
        assert_eq!(b[6], Block::Code("rs".into(), "fn x() {}".into()));
        assert_eq!(b[7], Block::Table(vec![vec!["a".into(), "b".into()], vec!["1".into(), "2".into()]]));
        assert_eq!(blocks("```\nopen"), vec![Block::Code(String::new(), "open".into())]);
        assert_eq!(code_blocks("x\n```\ny\n```"), vec!["y".to_string()]);
    }

    #[test]
    fn finished_shell_calls_fold_and_open_by_any_member() {
        let entries = vec![tool(0, "Bash", "done"), tool(1, "shell", "done"), tool(2, "Bash", "running")];
        let closed = transcript(&entries, &View::default());
        assert!(closed.contains("2 commands"));
        assert!(closed.contains("toggle:0"));
        assert!(!closed.contains("$ ls -la"));
        let open: HashSet<usize> = [1].into();
        let opened = transcript(&entries, &View { open, ..Default::default() });
        assert_eq!(opened.matches("$ ls -la").count(), 2);
        assert!(opened.contains("toggle:2"), "a running call keeps its own row");
        assert!(opened.starts_with(r"{\rtf1") && opened.ends_with('}'));
    }

    #[test]
    fn a_subagent_card_and_pending_approval_are_labelled() {
        let mut e = tool(4, "Task", "running");
        e.task = Some(Task { title: "Read the repo".into(), state: "running".into(), ..Default::default() });
        let text = transcript(&[e], &View { approval_pending: true, earlier: 3, ..Default::default() });
        assert!(text.contains("Read the repo") && text.contains("Needs approval"));
        assert!(text.contains("Show earlier messages (3 more)"));
    }

    #[test]
    fn assistant_code_blocks_get_a_copy_link_and_edits_a_summary() {
        let say = Entry { index: 3, kind: "assistant".into(), text: "a\n```\nx\n```\n```\ny\n```".into(), ..Default::default() };
        let mut edit = tool(4, "Edit", "done");
        edit.input = "src/a.rs".into();
        edit.added = 2;
        let doc = transcript(&[say, edit], &View::default());
        assert!(doc.contains("copy:3:0") && doc.contains("copy:3:1"));
        assert!(doc.contains("Edited 1 file +2"));
        assert!(!markdown("```\nx\n```").contains("copy:"), "plans have no copy links");
    }

    #[test]
    fn edits_are_summed_per_file() {
        let mut a = tool(0, "Edit", "done");
        a.input = "src/a.rs".into();
        a.added = 3;
        a.removed = 1;
        let mut b = a.clone();
        b.added = 2;
        let mut c = a.clone();
        c.input = "src/b.rs".into();
        let (label, files) = edit_summary(&[a, b, c]).unwrap();
        assert_eq!(label, "Edited 2 files +8 \u{2212}3");
        assert_eq!(files[0], ("src/a.rs".into(), 5, 2));
    }
}
