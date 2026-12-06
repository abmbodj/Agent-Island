//! The shell's state on the UI thread: the latest snapshot and chat list, the list's route and page, the
//! open screen and the answer in flight. Window procedures borrow it briefly and never across a Win32 call
//! that could re-enter them.
use super::settings;
use crate::lines::Route;
use crate::entries::{Entry, EntryId, List};
use crate::model::{Chat, Key, Snapshot};
use crate::respond::Responder;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Screen {
    #[default]
    List,
    /// A conversation: an island chat by id, or a session's history.
    Chat(Conversation),
    Compose,
    Setup,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Conversation {
    Saved(u64),
    History(Key),
}

#[derive(Default)]
pub struct App {
    pub snapshot: Snapshot,
    pub chats: Vec<Chat>,
    pub chat_revision: String,
    pub list: List,
    pub archived: HashSet<Key>,
    pub titles: HashMap<String, String>,
    pub route: Route,
    pub page: usize,
    pub open_groups: HashSet<Key>,
    pub expanded_project: Option<String>,
    pub search: String,
    pub results: Vec<Entry>,
    pub screen: Screen,
    pub responder: Responder,
    pub confirming_delete: Option<u64>,
    /// Attention ids already announced, so a sound or auto-show happens once per request.
    pub seen: HashSet<u64>,
    /// Each session's state in the last snapshot; `None` before the first.
    pub states: Option<HashMap<Key, crate::model::State>>,
    /// When Codex usage was last read live; 0 sends the next read at once.
    pub codex_usage_at: i64,
    /// When queued handoffs were last offered for launch.
    pub handoff_at: i64,
}

thread_local! {
    pub static APP: RefCell<App> = RefCell::new(App::load());
}

/// Borrow the app; `None` while another frame holds it (a re-entrant message), which callers skip.
pub fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().map(|mut a| f(&mut a)))
}

impl App {
    fn load() -> App {
        let archived = settings::json("archivedSessions").as_array().map(|a| a.iter().filter_map(|v| v.as_str()).filter_map(Key::parse).collect()).unwrap_or_default();
        let titles = settings::json("sessionTitles").as_object().map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect()).unwrap_or_default();
        App { archived, titles, ..Default::default() }
    }

    pub fn title(&self, key: &Key, fallback: &str) -> String {
        if let Some(t) = self.titles.get(&key.stored()) {
            return t.clone();
        }
        let saved = self.chats.iter().find(|c| c.agent == key.agent && c.session_id.as_deref() == Some(&key.id));
        match saved {
            Some(c) if !c.title.is_empty() => c.title.clone(),
            _ if !fallback.is_empty() => fallback.to_string(),
            _ => "Untitled session".into(),
        }
    }

    pub fn rebuild(&mut self) {
        let titles = |k: &Key, f: &str| self.title(k, f);
        self.list = List::new(&self.snapshot, &self.chats, &self.archived, titles);
        if self.route == Route::Search {
            self.results = self.list.search(&self.search);
        }
    }

    /// Apply a `chatList` reply (null when nothing changed); returns whether anything changed.
    pub fn take_chats(&mut self, reply: &Value) -> bool {
        let Some(chats) = reply.get("chats").and_then(|c| serde_json::from_value::<Vec<Chat>>(c.clone()).ok()) else { return false };
        self.chat_revision = reply["revision"].as_str().unwrap_or_default().to_string();
        if chats == self.chats {
            return false;
        }
        self.chats = chats;
        self.rebuild();
        true
    }

    pub fn chat_list_request(&self) -> Value {
        json!({"op": "chatList", "revision": self.chat_revision})
    }

    pub fn set_archived(&mut self, key: &Key, on: bool) {
        if on {
            self.archived.insert(key.clone());
        } else {
            self.archived.remove(key);
        }
        let mut stored: Vec<String> = self.archived.iter().map(Key::stored).collect();
        stored.sort();
        settings::set_json("archivedSessions", &json!(stored));
        self.rebuild();
    }

    pub fn rename(&mut self, key: &Key, title: &str) {
        let title = crate::model::clean_title(title);
        if title.is_empty() {
            self.titles.remove(&key.stored());
        } else {
            self.titles.insert(key.stored(), title);
        }
        settings::set_json("sessionTitles", &json!(self.titles));
        self.rebuild();
    }

    pub fn go(&mut self, route: Route) {
        self.route = route;
        self.page = 0;
    }

    /// What a row opens: its island chat, else the session's history.
    pub fn open(&mut self, id: &EntryId) {
        let entry = self.list.entries.iter().chain(&self.list.archived).find(|e| &e.id == id).cloned();
        let Some(entry) = entry else { return };
        if let Some(key) = &entry.session {
            self.acknowledge(key);
        }
        self.screen = match (entry.saved, &entry.session) {
            (Some(saved), _) => Screen::Chat(Conversation::Saved(saved)),
            (None, Some(key)) => Screen::Chat(Conversation::History(key.clone())),
            (None, None) => return,
        };
    }

    /// Opening a finished session counts as seeing it, as on macOS.
    pub fn acknowledge(&mut self, key: &Key) {
        if let Some(s) = self.snapshot.session(key).filter(|s| s.state == crate::model::State::Finished) {
            super::send(&json!({"type": "viewed", "agent": key.agent, "id": key.id, "finishedSince": s.since}));
        }
    }
}
