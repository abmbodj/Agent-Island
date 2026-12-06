//! The list's model: live sessions and island chats merged into sections, search, and pages that fit
//! the panel. Ported from the macOS app's SessionList and Pager, and tested on every system.
use crate::model::{Chat, Key, Millis, Project, Snapshot, State};
use std::collections::{HashMap, HashSet};

#[derive(Clone, PartialEq, Eq, Debug, Hash)]
pub enum EntryId {
    Session(Key),
    Saved(u64),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Entry {
    pub id: EntryId,
    pub session: Option<Key>,
    pub saved: Option<u64>,
    pub agent: String,
    pub title: String,
    pub project: Project,
    pub state: State,
    pub since: Millis,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Group {
    pub project: Project,
    pub entries: Vec<Entry>,
}

/// Live sessions and island chats merged into the list's sections. A chat that needs input stays out of
/// the archive, so a request is never buried.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct List {
    pub entries: Vec<Entry>,
    pub waiting: Vec<Entry>,
    pub running: Vec<Entry>,
    pub finished: Vec<Entry>,
    pub groups: Vec<Group>,
    pub archived: Vec<Entry>,
}

impl List {
    pub fn new(snapshot: &Snapshot, chats: &[Chat], archived: &HashSet<Key>, title: impl Fn(&Key, &str) -> String) -> List {
        let mut by_session: HashMap<Key, &Chat> = HashMap::new();
        for chat in chats {
            if let Some(sid) = chat.session_id.as_deref().filter(|s| !s.is_empty()) {
                by_session.entry(Key::new(&chat.agent, sid)).or_insert(chat);
            }
        }
        let live: HashSet<Key> = snapshot.sessions.iter().map(|s| Key::new(&s.agent, &s.id)).collect();
        let open = snapshot.sessions.iter().map(|s| {
            let key = Key::new(&s.agent, &s.id);
            let chat = by_session.get(&key);
            let inline = chat.is_some_and(|c| c.state() == State::NeedsInput) && matches!(s.state, State::Idle | State::Working);
            let path = s.project_root.clone().unwrap_or_else(|| if s.cwd.is_empty() { chat.map(|c| c.cwd.clone()).unwrap_or_default() } else { s.cwd.clone() });
            Entry {
                id: chat.map(|c| EntryId::Saved(c.id)).unwrap_or(EntryId::Session(key.clone())),
                session: Some(key.clone()),
                saved: chat.map(|c| c.id),
                agent: s.agent.clone(),
                title: title(&key, &s.project),
                project: Project::new(&path),
                state: if inline { State::NeedsInput } else { s.state },
                since: s.since,
            }
        });
        let saved_only = chats.iter().rev().filter_map(|c| {
            let key = c.session_id.as_deref().filter(|s| !s.is_empty()).map(|sid| Key::new(&c.agent, sid));
            if key.as_ref().is_some_and(|k| live.contains(k)) {
                return None;
            }
            let fallback = if c.title.is_empty() { Project::new(&c.cwd).name() } else { c.title.clone() };
            Some(Entry {
                id: EntryId::Saved(c.id),
                title: key.as_ref().map(|k| title(k, &fallback)).unwrap_or(fallback),
                session: key,
                saved: Some(c.id),
                agent: c.agent.clone(),
                project: Project::new(&c.cwd),
                state: c.state(),
                since: 0,
            })
        });
        let mut all: Vec<Entry> = open.chain(saved_only).collect();
        let mut paths_by_name: HashMap<String, HashSet<String>> = HashMap::new();
        for e in &all {
            paths_by_name.entry(e.project.name()).or_default().insert(e.project.id.clone());
        }
        for e in &mut all {
            if !e.project.id.is_empty() && paths_by_name.get(&e.project.name()).is_some_and(|p| p.len() > 1) {
                e.project.hint = Some(e.project.id.clone());
            }
        }
        let is_archived = |e: &Entry| e.state != State::NeedsInput && e.session.as_ref().is_some_and(|k| archived.contains(k));
        let (hidden, rows): (Vec<Entry>, Vec<Entry>) = all.into_iter().partition(is_archived);
        let pick = |s: State| rows.iter().filter(|e| e.state == s).cloned().collect::<Vec<_>>();
        let waiting = pick(State::NeedsInput);
        let running = pick(State::Working);
        let mut finished = pick(State::Finished);
        finished.sort_by(|a, b| b.since.cmp(&a.since));
        let quiet: Vec<Entry> = rows.iter().filter(|e| !matches!(e.state, State::NeedsInput | State::Working | State::Finished)).cloned().collect();
        let mut groups: Vec<Group> = Vec::new();
        for e in &quiet {
            match groups.iter_mut().find(|g| g.project.id == e.project.id) {
                Some(g) => g.entries.push(e.clone()),
                None => groups.push(Group { project: e.project.clone(), entries: vec![e.clone()] }),
            }
        }
        groups.sort_by(|a, b| a.project.name().to_lowercase().cmp(&b.project.name().to_lowercase()).then(a.project.id.cmp(&b.project.id)));
        let entries = [waiting.clone(), running.clone(), finished.clone(), quiet].concat();
        List { entries, waiting, running, finished, groups, archived: hidden }
    }

    /// Every word must appear in the title or project name, ignoring case.
    pub fn search(&self, query: &str) -> Vec<Entry> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        self.entries.iter().filter(|e| {
            let text = format!("{} {}", e.title, e.project.name()).to_lowercase();
            words.iter().all(|w| text.contains(w))
        }).cloned().collect()
    }
}

/// Fixed-height lines split into pages that fit the panel, so the list never scrolls. Once the list needs
/// more than one page, every page reserves room for the page control; a line that keeps with the next
/// never ends a page.
#[derive(Clone, PartialEq, Debug)]
pub struct Pager {
    pub pages: Vec<std::ops::Range<usize>>,
}

impl Pager {
    pub fn new(heights: &[f32], capacity: f32, control: f32, keeps_with_next: &[bool]) -> Pager {
        let n = heights.len();
        if heights.iter().sum::<f32>() <= capacity {
            return Pager { pages: std::iter::once(0..n).collect() };
        }
        let room = capacity - control;
        let mut pages = vec![];
        let mut start = 0;
        while start < n {
            let (mut end, mut used) = (start, 0.0);
            while end < n && used + heights[end] <= room {
                used += heights[end];
                end += 1;
            }
            if end == start {
                end = start + 1;
            }
            while end - 1 > start && end < n && keeps_with_next.get(end - 1).copied().unwrap_or(false) {
                end -= 1;
            }
            pages.push(start..end);
            start = end;
        }
        Pager { pages }
    }

    pub fn page_of(&self, line: usize) -> usize {
        self.pages.iter().position(|r| r.contains(&line)).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Session;

    fn session(agent: &str, id: &str, state: State, cwd: &str) -> Session {
        Session { agent: agent.into(), id: id.into(), state, cwd: cwd.into(), project: Project::new(cwd).name(), ..Default::default() }
    }

    #[test]
    fn the_list_sorts_sessions_into_sections() {
        let mut snap = Snapshot::default();
        snap.sessions = vec![
            session("claude", "w", State::Working, "C:\\a\\one"),
            session("claude", "n", State::NeedsInput, "C:\\a\\one"),
            session("codex", "i", State::Idle, "C:\\b\\one"),
            session("codex", "x", State::Idle, "C:\\b\\two"),
        ];
        let chats = vec![Chat { id: 3, agent: "claude".into(), cwd: "C:\\c".into(), title: "Fix it".into(), status: "idle".into(), ..Default::default() }];
        let archived: HashSet<Key> = [Key::new("codex", "x")].into();
        let list = List::new(&snap, &chats, &archived, |_, fallback| fallback.to_string());
        assert_eq!(list.waiting.len(), 1);
        assert_eq!(list.running.len(), 1);
        assert_eq!(list.archived.len(), 1);
        assert_eq!(list.groups.iter().map(|g| g.project.name()).collect::<Vec<_>>(), ["c", "one"]);
        let one = &list.groups[1].entries[0];
        assert_eq!(one.project.hint.as_deref(), Some("C:\\b\\one"), "two projects named one get their path as a hint");
        assert_eq!(list.search("fix").len(), 1);
        assert_eq!(list.search("ONE").len(), 3);
    }

    #[test]
    fn a_chat_waiting_inline_counts_as_needing_input() {
        let mut snap = Snapshot::default();
        snap.sessions = vec![session("claude", "s", State::Working, "C:\\a")];
        let chats = vec![Chat { id: 1, agent: "claude".into(), session_id: Some("s".into()), needs_input: true, status: "running".into(), ..Default::default() }];
        let list = List::new(&snap, &chats, &HashSet::new(), |_, f| f.to_string());
        assert_eq!(list.entries.len(), 1);
        assert_eq!(list.waiting[0].id, EntryId::Saved(1));
    }

    #[test]
    fn pages_fit_and_never_end_on_a_title() {
        let p = Pager::new(&[26.0, 72.0, 72.0], 300.0, 32.0, &[true, false, false]);
        assert_eq!(p.pages, vec![0..3]);
        let p = Pager::new(&[26.0, 72.0, 72.0, 26.0, 72.0, 72.0], 200.0, 32.0, &[true, false, false, true, false, false]);
        assert_eq!(p.pages, vec![0..2, 2..3, 3..5, 5..6]);
        assert_eq!(p.page_of(4), 2);
    }
}
