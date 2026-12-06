//! Open a pull request for a finished session's branch, from its row's menu. The core decides when a
//! branch is ready (`prReady`: pushed, on github.com, with `gh`) and writes the PR (`prCreate`); git and gh
//! run on a worker thread, checked only when the panel opens, as on macOS.
use super::app;
use super::util::wide;
use crate::model::{Session, State};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW};

pub mod tag {
    pub const READY: u32 = 20;
    pub const CREATED: u32 = 21;
}

/// Row menu ids for the PR item.
pub const OPEN: u32 = 5;
pub const CANCEL: u32 = 6;
/// "Open pull request into" the n-th base branch the core lists (the default first), up to ten.
pub const BASE: u32 = 30;
const BASES: usize = 10;
pub const VIEW: u32 = 7;

#[derive(Clone)]
enum Pr {
    Ready(Value),
    Writing(Value),
    Done(String),
    Failed(Value),
}

thread_local! {
    static PRS: RefCell<HashMap<String, Pr>> = RefCell::new(HashMap::new());
}

/// The turn is over and the branch may be ready: Claude Desktop offered a PR, or a CLI turn ended.
fn eligible(s: &Session) -> bool {
    if s.pr_offer.is_some() { s.state != State::Working } else { matches!(s.state, State::Finished | State::Idle) }
}

/// Check eligible sessions' branches; in-flight and finished ones are left alone.
pub fn refresh() {
    let targets: Vec<(String, String, bool)> = app::with(|a| {
        PRS.with_borrow_mut(|p| p.retain(|id, pr| matches!(pr, Pr::Writing(_)) || a.snapshot.sessions.iter().any(|s| &s.id == id && eligible(s))));
        a.snapshot.sessions.iter()
            .filter(|s| eligible(s) && PRS.with_borrow(|p| matches!(p.get(&s.id), None | Some(Pr::Ready(_)))))
            .map(|s| (s.id.clone(), s.cwd.clone(), s.pr_offer.is_some()))
            .collect()
    })
    .unwrap_or_default();
    if targets.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        for (id, cwd, offered) in targets {
            let reply = super::call_now(&json!({"op": "prReady", "cwd": cwd, "offered": offered}));
            super::deliver(tag::READY, json!({"id": id, "ready": reply["ok"]}));
        }
    });
}

/// A worker's result, back on the UI thread.
pub fn reply(t: u32, v: Value) {
    let Some(id) = v["id"].as_str().map(str::to_string) else { return };
    match t {
        tag::READY => PRS.with_borrow_mut(|p| {
            if matches!(p.get(&id), None | Some(Pr::Ready(_))) {
                match v["ready"].is_object() {
                    true => p.insert(id, Pr::Ready(v["ready"].clone())),
                    false => p.remove(&id),
                };
            }
        }),
        tag::CREATED => {
            let ready = PRS.with_borrow(|p| match p.get(&id) {
                Some(Pr::Writing(r)) => Some(r.clone()),
                _ => None,
            });
            let Some(ready) = ready else { return };
            let result = &v["result"];
            let next = match (result["ok"]["url"].as_str(), result["error"].as_str()) {
                (Some(url), _) => {
                    super::util::open(url);
                    Pr::Done(url.to_string())
                }
                (None, Some("Cancelled")) => Pr::Ready(ready),
                (None, error) => {
                    let text = wide(format!("Agent Island couldn't open the pull request: {}", error.unwrap_or("no reason given")));
                    unsafe { MessageBoxW(super::panel::hwnd(), text.as_ptr(), wide("Agent Island").as_ptr(), MB_ICONERROR) };
                    Pr::Failed(ready)
                }
            };
            PRS.with_borrow_mut(|p| p.insert(id, next));
        }
        _ => {}
    }
}

/// The branches a ready PR can go into: its default base first, then the others the core found.
fn bases(r: &Value) -> Vec<String> {
    let default = r["base"].as_str().unwrap_or("main").to_string();
    let mut all = vec![default.clone()];
    all.extend(r["bases"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|b| *b != default).map(str::to_string));
    all.truncate(BASES);
    all
}

/// The PR items for a session's row menu, if its branch has any: one per base branch when ready.
pub fn menu_items(session: &str) -> Vec<(u32, String)> {
    PRS.with_borrow(|p| match p.get(session) {
        Some(Pr::Ready(r)) => bases(r).into_iter().enumerate().map(|(n, b)| (BASE + n as u32, format!("Open pull request into {b}"))).collect(),
        Some(Pr::Writing(_)) => vec![(CANCEL, "Cancel pull request".into())],
        Some(Pr::Done(_)) => vec![(VIEW, "View pull request".into())],
        Some(Pr::Failed(r)) => vec![(OPEN, format!("Retry pull request into {}", r["base"].as_str().unwrap_or("main")))],
        None => vec![],
    })
}

/// Whether a row menu id belongs to the PR items.
pub fn owns(id: u32) -> bool {
    matches!(id, OPEN | CANCEL | VIEW) || (BASE..BASE + BASES as u32).contains(&id)
}

pub fn act(id: u32, s: &Session) {
    match id {
        OPEN | BASE..=u32::MAX => {
            let ready = PRS.with_borrow(|p| match p.get(&s.id) {
                Some(Pr::Ready(r) | Pr::Failed(r)) => Some(r.clone()),
                _ => None,
            });
            let Some(mut ready) = ready else { return };
            // The chosen base stays with the attempt, so Retry goes into the same branch.
            if id >= BASE {
                let Some(base) = bases(&ready).into_iter().nth((id - BASE) as usize) else { return };
                ready["base"] = json!(base);
            }
            PRS.with_borrow_mut(|p| p.insert(s.id.clone(), Pr::Writing(ready.clone())));
            let req = json!({"op": "prCreate", "cwd": s.cwd, "agent": s.agent, "base": ready["base"], "recap": s.pr_offer.clone().unwrap_or_default()});
            let sid = s.id.clone();
            std::thread::spawn(move || {
                let result = super::call_now(&req);
                super::deliver(tag::CREATED, json!({"id": sid, "result": result}));
            });
        }
        CANCEL => {
            let req = json!({"op": "prCancel", "cwd": s.cwd});
            std::thread::spawn(move || super::send_call(&req));
        }
        VIEW => {
            if let Some(Pr::Done(url)) = PRS.with_borrow(|p| p.get(&s.id).cloned()) {
                super::util::open(&url);
            }
        }
        _ => {}
    }
}
