//! First-run setup inside the panel: what Agent Island will add to the agents' configs, each change
//! with its file and a short diff, then Set Up or Not Now. The same plan and apply calls as macOS.
use super::app::App;
use super::panel::{Act, Frame, Look};
use super::util::{Font, color};
use serde_json::{Value, json};
use std::cell::RefCell;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::UI::WindowsAndMessaging::{IDYES, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONQUESTION, MB_YESNO, MessageBoxW};

#[derive(Default)]
struct Plan {
    items: Vec<Value>,
    selected: Vec<bool>,
    error: Option<String>,
}

thread_local! {
    static PLAN: RefCell<Plan> = RefCell::new(Plan::default());
}

pub const APPLY: u32 = 50;
pub const SKIP: u32 = 51;
pub const TOGGLE: u32 = 60;

/// Load the plan; nothing to set up returns false.
pub fn load() -> bool {
    let reply = super::call_now(&json!({"op": "planInstall"}));
    let items = reply["ok"].as_array().cloned().unwrap_or_default();
    let n = items.len();
    PLAN.with_borrow_mut(|p| *p = Plan { items, selected: vec![true; n], error: None });
    n > 0
}

pub fn custom(n: u32) -> bool {
    match n {
        APPLY => {
            let ids: Vec<Value> = PLAN.with_borrow(|p| p.items.iter().zip(&p.selected).filter(|(_, on)| **on).map(|(i, _)| i["id"].clone()).collect());
            let reply = super::call_now(&json!({"op": "applyInstall", "ids": ids}));
            match reply["error"].as_str() {
                Some(e) => PLAN.with_borrow_mut(|p| p.error = Some(e.to_string())),
                None => finish(),
            }
            true
        }
        SKIP => {
            finish();
            true
        }
        t if (TOGGLE..TOGGLE + 10).contains(&t) => {
            PLAN.with_borrow_mut(|p| {
                if let Some(s) = p.selected.get_mut((t - TOGGLE) as usize) {
                    *s = !*s;
                }
            });
            true
        }
        _ => false,
    }
}

fn finish() {
    super::settings::set_flag("setupDone", true);
    super::app::with(|a| a.screen = super::app::Screen::List);
}

pub fn layout(_app: &App, f: &mut Frame) {
    let pad = f.px(20.0);
    let (left, right) = (pad, f.width - pad);
    f.y = f.px(18.0);
    f.para(left, right, "Set up Agent Island", Font::Title, color::INK, 1);
    f.y += f.px(4.0);
    f.para(left, right, "Agent Island adds hooks to your agents' settings so it can see sessions and answer requests. Every change is backed up, and Remove Integrations in the tray menu puts the files back.", Font::Body, color::SECONDARY, 4);
    f.y += f.px(12.0);
    let (items, selected, error) = PLAN.with_borrow(|p| (p.items.clone(), p.selected.clone(), p.error.clone()));
    for (n, item) in items.iter().enumerate().take(10) {
        let on = selected.get(n).copied().unwrap_or(false);
        let title = item["title"].as_str().unwrap_or_default();
        let h = f.px(28.0);
        let label = format!("{}   {title}", if on { "\u{2611}" } else { "\u{2610}" });
        let look = Look::Plain { label, font: Font::Strong, color: color::INK, fill: None, left: true };
        f.button(RECT { left, top: f.y, right, bottom: f.y + h }, look, Act::Custom(TOGGLE + n as u32), format!("{title}, {}", if on { "selected" } else { "not selected" }));
        f.y += h;
        f.para(left + f.px(28.0), right, item["path"].as_str().unwrap_or_default(), Font::Small, color::MUTED, 1);
        if let Some(note) = item["note"].as_str() {
            f.para(left + f.px(28.0), right, note, Font::Small, color::AMBER, 2);
        }
        let diff: String = item["diff"].as_str().unwrap_or_default().lines().filter(|l| l.starts_with('+') && !l.starts_with("+++")).take(4).collect::<Vec<_>>().join("\n");
        f.para(left + f.px(28.0), right, &diff, Font::Mono, color::ADDED, 4);
        f.y += f.px(8.0);
    }
    if let Some(e) = error {
        f.para(left, right, &e, Font::Small, color::REMOVED, 3);
    }
    f.y += f.px(8.0);
    let h = f.px(30.0);
    let w = f.measure("Set Up", Font::Strong) + f.px(24.0);
    f.chip(right - w, f.y, h, "Set Up", Act::Custom(APPLY), true);
    let skip = f.measure("Not Now", Font::Strong) + f.px(24.0);
    f.chip(right - w - skip - f.px(8.0), f.y, h, "Not Now", Act::Custom(SKIP), false);
    f.y += h + f.px(18.0);
}

fn message(owner: HWND, text: &str, style: u32) -> i32 {
    let (text, title) = (super::util::wide(text), super::util::wide("Agent Island"));
    unsafe { MessageBoxW(owner, text.as_ptr(), title.as_ptr(), style) }
}

/// Remove Integrations: list the files Agent Island changed, then take out only its own entries (the
/// macOS "Remove", which keeps any later edits of yours). The hooks stop reporting until Set Up runs again.
pub fn remove(owner: HWND) {
    let plan = super::call_now(&json!({"op": "planUninstall"}));
    let paths: Vec<String> = plan["ok"].as_array().into_iter().flatten().filter_map(|i| i["path"].as_str().map(str::to_string)).collect();
    if paths.is_empty() {
        message(owner, "Agent Island hasn't changed any agent settings, so there is nothing to remove.", MB_ICONINFORMATION);
        return;
    }
    let text = format!("Remove Agent Island's hooks from these files? Your other settings stay as they are.\n\n{}", paths.join("\n"));
    if message(owner, &text, MB_YESNO | MB_ICONQUESTION) != IDYES {
        return;
    }
    let reply = super::call_now(&json!({"op": "applyUninstall", "mode": "surgical"}));
    match reply["error"].as_str() {
        Some(e) => {
            message(owner, &format!("Agent Island couldn't remove its hooks: {e}"), MB_ICONERROR);
        }
        None => super::settings::set_flag("setupDone", true),
    }
}
