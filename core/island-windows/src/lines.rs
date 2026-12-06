//! The session list as fixed-height lines for one route, in reading order, ported from the macOS
//! SessionListView. The pager splits these into pages, so the list never scrolls.
use crate::entries::{Entry, EntryId, Group, List};
use crate::model::{Key, Snapshot, detail};
use std::collections::HashSet;

pub const TITLE: f32 = 26.0;
pub const ROW: f32 = 72.0;
pub const SHORT_ROW: f32 = 54.0;
pub const SUBAGENT: f32 = 24.0;
pub const BROWSE: f32 = 28.0;
pub const PROJECT: f32 = 30.0;
pub const PAGE_CONTROL: f32 = 32.0;
/// Rows shown per activity section before "View all".
pub const ACTIVITY_PREVIEW: usize = 3;
pub const PROJECT_PREVIEW: usize = 5;

#[derive(Clone, PartialEq, Eq, Debug, Hash, Default)]
pub enum Route {
    #[default]
    Activity,
    Waiting,
    Running,
    Project(String),
    Archived,
    Search,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Line {
    Title(String),
    Entry { entry: Entry, height: f32, show_provider: bool, finished: bool, indented: bool },
    Subagent { parent: Key, index: usize },
    Browse(String, Route),
    Project(Group),
}

impl Line {
    pub fn height(&self) -> f32 {
        match self {
            Line::Title(_) => TITLE,
            Line::Entry { height, .. } => *height,
            Line::Subagent { .. } => SUBAGENT,
            Line::Browse(..) => BROWSE,
            Line::Project(_) => PROJECT,
        }
    }

    /// A section title never ends a page.
    pub fn keeps_with_next(&self) -> bool {
        matches!(self, Line::Title(_))
    }
}

/// What the list needs beyond the sessions themselves.
#[derive(Default)]
pub struct Context<'a> {
    pub route: Route,
    pub open_groups: HashSet<Key>,
    pub expanded_project: Option<String>,
    pub search_results: &'a [Entry],
    pub confirming_delete: Option<u64>,
    /// Sessions showing a jump hint keep the taller row.
    pub hinted: HashSet<String>,
}

/// Rows without a second line (finished, idle, a chat) are shorter; the pager uses these exact heights.
pub fn entry_height(entry: &Entry, snapshot: &Snapshot, cx: &Context) -> f32 {
    if let EntryId::Saved(id) = entry.id {
        if cx.confirming_delete == Some(id) {
            return ROW;
        }
    }
    match entry.session.as_ref().and_then(|k| snapshot.session(k)) {
        Some(s) if cx.hinted.contains(&s.id) || detail(entry.state, Some(s)).is_some() => ROW,
        _ => SHORT_ROW,
    }
}

pub fn build(list: &List, snapshot: &Snapshot, cx: &Context) -> Vec<Line> {
    let mut out = vec![];
    let entries = |out: &mut Vec<Line>, items: &[Entry], show_provider: bool, finished: bool, indented: bool| {
        for entry in items {
            out.push(Line::Entry { entry: entry.clone(), height: entry_height(entry, snapshot, cx), show_provider, finished, indented });
            if let Some(key) = entry.session.as_ref().filter(|k| cx.open_groups.contains(*k)) {
                if let Some(s) = snapshot.session(key) {
                    out.extend((0..s.subagents.len()).map(|index| Line::Subagent { parent: key.clone(), index }));
                }
            }
        }
    };
    let title = |t: &str| Line::Title(t.to_string());
    match &cx.route {
        Route::Activity => {
            if list.entries.is_empty() {
                out.push(title("No tracked chats"));
            }
            if !list.waiting.is_empty() {
                let n = list.waiting.len();
                out.push(Line::Title(format!("Needs input ({n})")));
                entries(&mut out, &list.waiting[..n.min(ACTIVITY_PREVIEW)], false, false, false);
                if n > ACTIVITY_PREVIEW {
                    out.push(Line::Browse(format!("View all {n} waiting"), Route::Waiting));
                }
            }
            if !list.running.is_empty() {
                let n = list.running.len();
                out.push(Line::Title(format!("Running ({n})")));
                entries(&mut out, &list.running[..n.min(ACTIVITY_PREVIEW)], false, false, false);
                if n > ACTIVITY_PREVIEW {
                    out.push(Line::Browse(format!("View all {n} running"), Route::Running));
                }
            }
            if !list.finished.is_empty() {
                out.push(title("Recently finished"));
                entries(&mut out, &list.finished, false, true, false);
            }
            if !list.groups.is_empty() {
                out.push(title("By project"));
                for group in &list.groups {
                    out.push(Line::Project(group.clone()));
                    if cx.expanded_project.as_deref() == Some(group.project.id.as_str()) {
                        let n = group.entries.len();
                        entries(&mut out, &group.entries[..n.min(PROJECT_PREVIEW)], false, false, true);
                        if n > PROJECT_PREVIEW {
                            out.push(Line::Browse(format!("Browse all {n}"), Route::Project(group.project.id.clone())));
                        }
                    }
                }
            }
            if !list.archived.is_empty() {
                out.push(Line::Browse(format!("Archived ({})", list.archived.len()), Route::Archived));
            }
        }
        Route::Waiting => {
            if list.waiting.is_empty() {
                out.push(title("No chats need input"));
            }
            entries(&mut out, &list.waiting, false, false, false);
        }
        Route::Running => {
            if list.running.is_empty() {
                out.push(title("No running chats"));
            }
            entries(&mut out, &list.running, false, false, false);
        }
        Route::Project(id) => {
            let items = list.groups.iter().find(|g| &g.project.id == id).map(|g| g.entries.as_slice()).unwrap_or_default();
            if items.is_empty() {
                out.push(title("No chats in this project"));
            }
            entries(&mut out, items, false, false, false);
        }
        Route::Archived => entries(&mut out, &list.archived, false, false, false),
        Route::Search => {
            if cx.search_results.is_empty() {
                out.push(title("No matching chats"));
            }
            entries(&mut out, cx.search_results, true, false, false);
        }
    }
    out
}

/// The list header's title for a route.
pub fn heading(list: &List, route: &Route) -> String {
    match route {
        Route::Activity => "Sessions".into(),
        Route::Waiting => format!("Needs input ({})", list.waiting.len()),
        Route::Running => format!("Running ({})", list.running.len()),
        Route::Project(id) => list.groups.iter().find(|g| &g.project.id == id).map(|g| g.project.name()).unwrap_or_else(|| crate::model::Project::new(id).name()),
        Route::Archived => format!("Archived ({})", list.archived.len()),
        Route::Search => "Search".into(),
    }
}

/// What is running at a glance, beside "Sessions".
pub fn activity_summary(list: &List) -> String {
    let active = list.waiting.len() + list.running.len();
    let mut parts = vec![if active == 0 { "Nothing running".to_string() } else { format!("{active} active") }];
    if !list.waiting.is_empty() {
        let n = list.waiting.len();
        parts.push(format!("{n} need{} you", if n == 1 { "s" } else { "" }));
    }
    parts.join(" \u{b7} ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Project, Session, State, Subagent};

    fn entry(id: &str, state: State) -> Entry {
        Entry {
            id: EntryId::Session(Key::new("claude", id)),
            session: Some(Key::new("claude", id)),
            saved: None,
            agent: "claude".into(),
            title: id.into(),
            project: Project::new("/p"),
            state,
            since: 0,
        }
    }

    #[test]
    fn activity_previews_sections_and_links_to_the_rest() {
        let waiting: Vec<Entry> = (0..4).map(|i| entry(&format!("w{i}"), State::NeedsInput)).collect();
        let list = List { entries: waiting.clone(), waiting, ..Default::default() };
        let lines = build(&list, &Snapshot::default(), &Context::default());
        assert_eq!(lines[0], Line::Title("Needs input (4)".into()));
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[4], Line::Browse("View all 4 waiting".into(), Route::Waiting));
        assert_eq!(activity_summary(&list), "4 active \u{b7} 4 need you");
        assert_eq!(build(&List::default(), &Snapshot::default(), &Context::default()), vec![Line::Title("No tracked chats".into())]);
    }

    #[test]
    fn rows_with_a_second_line_are_taller_and_open_groups_list_subagents() {
        let s = Session {
            id: "a".into(),
            agent: "claude".into(),
            state: State::Working,
            activity: "Reading".into(),
            subagents: vec![Subagent::default(), Subagent::default()],
            ..Default::default()
        };
        let snapshot = Snapshot { sessions: vec![s], ..Default::default() };
        let e = entry("a", State::Working);
        let list = List { entries: vec![e.clone()], running: vec![e.clone()], ..Default::default() };
        let mut cx = Context::default();
        cx.open_groups.insert(Key::new("claude", "a"));
        let lines = build(&list, &snapshot, &cx);
        assert_eq!(lines[1].height(), ROW);
        assert_eq!(lines.iter().filter(|l| matches!(l, Line::Subagent { .. })).count(), 2);
        assert_eq!(entry_height(&entry("gone", State::Idle), &snapshot, &cx), SHORT_ROW);
        assert_eq!(heading(&list, &Route::Running), "Running (1)");
    }
}
