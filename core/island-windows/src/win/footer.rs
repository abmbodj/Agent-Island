//! The usage footer under the list: each agent's rate-limit windows and credits, as on macOS. They are
//! folded away until asked for (the eye, or Ctrl+U) and stay as the user left them (`usageShown`).
use super::app::App;
use super::frame::{Act, Frame, Look};
use super::util::{Font, color, now_ms};
use crate::model::{AgentUsage, credits, until, window_label};
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::*;

pub fn shown() -> bool {
    super::settings::flag("usageShown", false)
}

pub fn toggle() {
    super::settings::set_flag("usageShown", !shown());
}

/// The agents with numbers to show; with none yet, both, each saying why.
fn agents(app: &App) -> Vec<(&'static str, Option<&AgentUsage>)> {
    let u = &app.snapshot.usage;
    let all = [("claude", u.claude.as_ref()), ("codex", u.codex.as_ref())];
    if all.iter().any(|(_, x)| x.is_some()) { all.into_iter().filter(|(_, x)| x.is_some()).collect() } else { all.to_vec() }
}

/// Credits from a read in the last 15 minutes; older ones may be from before a reset.
fn fresh_credits(u: Option<&AgentUsage>, now: i64) -> Option<String> {
    u?.credits.as_ref().filter(|c| now - c.observed_at <= 15 * 60 * 1000).map(credits)
}

const ROW: f32 = 26.0;
const CREDITS: f32 = 14.0;

pub fn height(app: &App, f: &Frame) -> i32 {
    let mut h = f.px(6.0) + f.px(20.0) + f.px(6.0);
    if shown() {
        let now = now_ms();
        for (_, u) in agents(app) {
            h += f.px(ROW) + f.px(6.0);
            if fresh_credits(u, now).is_some() {
                h += f.px(CREDITS);
            }
        }
    }
    h
}

/// Pinned under the screen below a hairline, as macOS's `UsageFooter`: a quiet Usage toggle, then a row per
/// provider with its mark and a meter per limit window (name and reset time over a 4 pt capsule and % left).
pub fn layout(app: &App, f: &mut Frame) {
    let (left, right) = (f.px(10.0), f.width - f.px(10.0));
    f.fill(RECT { left, top: f.y, right, bottom: f.y + f.px(1.0).max(1) }, color::LIFT_BLOCK, 0.0);
    f.y += f.px(6.0);
    let on = shown();
    // Segoe MDL2's eye (Windows 10 has no shut one): struck through while the meters show, as eye.slash.
    let glyph = '\u{E890}';
    let name = if on { "Hide usage (Ctrl+U)" } else { "Show usage (Ctrl+U)" };
    let h = f.px(20.0);
    let w = f.px(14.0) + f.px(4.0) + f.measure("Usage", Font::Small) + f.px(24.0);
    f.button(RECT { left, top: f.y, right: left + w, bottom: f.y + h }, Look::Toggle { glyph, label: "Usage".into(), shut: on }, Act::Usage, name);
    f.y += h + f.px(6.0);
    if !on {
        return;
    }
    let now = now_ms();
    for (agent, u) in agents(app) {
        let top = f.y;
        let row = f.px(ROW);
        let m = f.px(12.0);
        f.mark(RECT { left, top: top + (row - m) / 2, right: left + m, bottom: top + (row - m) / 2 + m }, agent, None);
        let name_x = left + m + f.px(6.0);
        f.text(RECT { left: name_x, top, right: left + f.px(100.0), bottom: top + row }, super::list::agent_name(agent), Font::Strong, color::INK, DT_VCENTER | DT_SINGLELINE);
        let x0 = left + f.px(112.0);
        let stale = u.filter(|u| now - u.observed_at > 15 * 60 * 1000).map(|u| format!("as of {} ago", crate::model::elapsed(u.observed_at, now)));
        match u.filter(|u| !u.windows.is_empty()) {
            Some(u) => {
                let n = u.windows.len() as i32;
                let gap = f.px(12.0);
                let col = (right - x0 - gap * (n - 1)) / n.max(1);
                for (i, w) in u.windows.iter().enumerate() {
                    let cl = x0 + i as i32 * (col + gap);
                    let cr = cl + col;
                    let line = f.px(13.0);
                    f.text(RECT { left: cl, top, right: cr, bottom: top + line }, window_label(&w.label), Font::Small, color::SECONDARY, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
                    let when = stale.clone().unwrap_or_else(|| format!("resets {}", until(w.resets_at, now)));
                    f.text(RECT { left: cl, top, right: cr, bottom: top + line }, when, Font::Small, color::MUTED, DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
                    let left_pct = (100.0 - w.used_percent).clamp(0.0, 100.0);
                    let low = left_pct <= 10.0;
                    let pct = format!("{}%", left_pct.round() as i64);
                    let pw = f.px(32.0);
                    let my = top + line + f.px(3.0);
                    let bar = f.px(4.0);
                    let track = RECT { left: cl, top: my + f.px(3.0), right: cr - pw - f.px(6.0), bottom: my + f.px(3.0) + bar };
                    f.fill(track, color::LIFT_RAISED, 2.0);
                    let fill_w = ((track.right - track.left) as f64 * left_pct / 100.0).round() as i32;
                    if fill_w > 0 {
                        f.fill(RECT { right: track.left + fill_w.max(bar), ..track }, if low { color::INK } else { color::INK_85 }, 2.0);
                    }
                    f.text(RECT { left: cr - pw, top: my - f.px(1.0), right: cr, bottom: my + f.px(11.0) }, pct, if low { Font::SmallStrong } else { Font::Small }, color::INK, DT_RIGHT | DT_SINGLELINE | DT_VCENTER);
                }
            }
            None => {
                let msg = if agent == "claude" { "Shows once Claude Code runs" } else { "No limits yet" };
                f.text(RECT { left: x0, top, right, bottom: top + row }, msg, Font::Small, color::SECONDARY, DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
            }
        }
        f.y += row;
        if let Some(c) = fresh_credits(u, now) {
            let ch = f.px(CREDITS);
            f.text(RECT { left: x0, top: f.y, right, bottom: f.y + ch }, "Credits", Font::Small, color::SECONDARY, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
            f.text(RECT { left: x0, top: f.y, right, bottom: f.y + ch }, c, Font::Small, color::MUTED, DT_RIGHT | DT_SINGLELINE | DT_VCENTER);
            f.y += ch;
        }
        f.y += f.px(6.0);
    }
}
