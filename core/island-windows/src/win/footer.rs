//! The usage footer under the list: each agent's rate-limit windows and credits, as on macOS.
use super::app::App;
use super::frame::Frame;
use super::util::{Font, color, now_ms};
use crate::model::{AgentUsage, credits, until, window_label};
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::*;

fn lines(app: &App) -> Vec<String> {
    let now = now_ms();
    let one = |name: &str, u: &Option<AgentUsage>| {
        let u = u.as_ref()?;
        let mut parts: Vec<String> = u.windows.iter().map(|w| {
            let reset = if w.resets_at > now { format!(", resets in {}", until(w.resets_at, now)) } else { String::new() };
            format!("{} {:.0}%{reset}", window_label(&w.label), w.used_percent)
        }).collect();
        if let Some(c) = &u.credits {
            parts.push(credits(c));
        }
        (!parts.is_empty()).then(|| format!("{name}  \u{b7}  {}", parts.join("  \u{b7}  ")))
    };
    [one("Claude", &app.snapshot.usage.claude), one("Codex", &app.snapshot.usage.codex)].into_iter().flatten().collect()
}

pub fn height(app: &App, f: &Frame) -> i32 {
    let n = lines(app).len() as i32;
    if n == 0 { 0 } else { f.px(10.0) + n * f.px(18.0) }
}

pub fn layout(app: &App, f: &mut Frame) {
    let all = lines(app);
    if all.is_empty() {
        return;
    }
    f.y += f.px(10.0);
    let (left, right) = (f.px(20.0), f.width - f.px(20.0));
    for l in all {
        f.text(RECT { left, top: f.y, right, bottom: f.y + f.px(18.0) }, l, Font::Small, color::MUTED, DT_SINGLELINE | DT_END_ELLIPSIS | DT_VCENTER);
        f.y += f.px(18.0);
    }
}
