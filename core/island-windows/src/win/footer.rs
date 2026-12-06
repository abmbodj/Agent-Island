//! The usage footer under the list: each agent's rate-limit windows and credits, as on macOS. They are
//! folded away until asked for (the eye, or Ctrl+U) and stay as the user left them (`usageShown`).
use super::app::App;
use super::frame::{Act, Frame, Look};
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

pub fn shown() -> bool {
    super::settings::flag("usageShown", false)
}

pub fn toggle() {
    super::settings::set_flag("usageShown", !shown());
}

pub fn height(app: &App, f: &Frame) -> i32 {
    let n = if shown() { lines(app).len() as i32 } else { 0 };
    f.px(10.0) + f.px(22.0) + n * f.px(18.0)
}

pub fn layout(app: &App, f: &mut Frame) {
    f.y += f.px(10.0);
    let (left, right) = (f.px(20.0), f.width - f.px(20.0));
    let on = shown();
    let eye = f.px(22.0);
    // Segoe MDL2: Hide (ED1A) while the meters show, View (E890) while they're folded away.
    let (glyph, name) = if on { ('\u{ED1A}', "Hide usage") } else { ('\u{E890}', "Show usage") };
    f.button(RECT { left, top: f.y, right: left + eye, bottom: f.y + eye }, Look::Icon(glyph), Act::Usage, name);
    let label = Look::Plain { label: "Usage".into(), font: Font::Small, color: color::MUTED, fill: None, left: true };
    let w = f.measure("Usage", Font::Small) + f.px(8.0);
    f.button(RECT { left: left + eye, top: f.y, right: left + eye + w, bottom: f.y + eye }, label, Act::Usage, name);
    f.y += eye;
    if !on {
        return;
    }
    for l in lines(app) {
        f.text(RECT { left, top: f.y, right, bottom: f.y + f.px(18.0) }, l, Font::Small, color::MUTED, DT_SINGLELINE | DT_END_ELLIPSIS | DT_VCENTER);
        f.y += f.px(18.0);
    }
}
