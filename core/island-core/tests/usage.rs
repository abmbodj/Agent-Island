use island_core::protocol::HookMessage;
use island_core::store::{LimitWindow, Store};
use serde_json::json;

fn statusline(payload: serde_json::Value) -> HookMessage {
    HookMessage { v: 1, agent: "statusline".into(), payload: payload.to_string(), env: Default::default(), tty: None, pids: vec![] }
}

const NOW_S: u64 = 1_791_750_000;

#[test]
fn claude_rate_limits_come_from_the_statusline_feed_and_never_create_sessions() {
    let mut s = Store::default();
    s.handle(
        &statusline(json!({"session_id":"abc","cwd":"/x","rate_limits":{
            "five_hour":{"used_percentage":42.4,"resets_at":NOW_S + 3600},
            "seven_day":{"used_percentage":18,"resets_at":NOW_S + 86400}}})),
        NOW_S * 1000,
    );
    let snap = s.snapshot();
    assert!(snap.sessions.is_empty());
    let c = snap.usage.claude.expect("claude usage");
    assert_eq!(c.observed_at, NOW_S * 1000);
    assert_eq!(c.windows.len(), 2);
    assert_eq!(c.windows[0].label, "5h");
    assert_eq!(c.windows[0].used_percent, 42.4);
    assert_eq!(c.windows[0].resets_at, (NOW_S + 3600) * 1000);
    assert_eq!(c.windows[1].label, "7d");
}

#[test]
fn a_window_disappears_once_its_reset_time_passes() {
    let mut s = Store::default();
    s.handle(
        &statusline(json!({"rate_limits":{
            "five_hour":{"used_percentage":90,"resets_at":NOW_S + 60},
            "seven_day":{"used_percentage":18,"resets_at":NOW_S + 86400}}})),
        NOW_S * 1000,
    );
    assert_eq!(s.next_deadline(), Some((NOW_S + 60) * 1000));
    s.tick((NOW_S + 60) * 1000);
    let c = s.snapshot().usage.claude.unwrap();
    assert_eq!(c.windows.iter().map(|w| w.label.as_str()).collect::<Vec<_>>(), ["7d"]);
}

#[test]
fn statusline_without_rate_limits_keeps_the_last_reliable_values() {
    let mut s = Store::default();
    s.handle(&statusline(json!({"rate_limits":{"five_hour":{"used_percentage":5,"resets_at":NOW_S + 60}}})), NOW_S * 1000);
    s.handle(&statusline(json!({"session_id":"x"})), NOW_S * 1000 + 5);
    assert_eq!(s.snapshot().usage.claude.unwrap().windows.len(), 1);
}

fn w(label: &str, used: f64, resets_at: u64) -> LimitWindow {
    LimitWindow { label: label.into(), used_percent: used, resets_at }
}

#[test]
fn usage_read_from_the_provider_replaces_the_last_reading_and_keeps_an_unstarted_window() {
    let mut s = Store::default();
    s.handle(&statusline(json!({"rate_limits":{"five_hour":{"used_percentage":90,"resets_at":NOW_S + 60}}})), NOW_S * 1000);
    s.set_usage("claude", vec![w("5h", 0.0, 0), w("7d", 31.0, (NOW_S + 86400) * 1000)], NOW_S * 1000 + 5);
    let c = s.snapshot().usage.claude.unwrap();
    assert_eq!(c.observed_at, NOW_S * 1000 + 5);
    assert_eq!(c.windows.iter().map(|w| (w.label.as_str(), w.used_percent)).collect::<Vec<_>>(), [("5h", 0.0), ("7d", 31.0)]);
    // A window that hasn't started has no reset to wait for, so it schedules nothing and survives ticks.
    assert_eq!(s.next_deadline(), Some((NOW_S + 86400) * 1000));
    s.tick(NOW_S * 1000 + 10_000);
    assert_eq!(s.snapshot().usage.claude.unwrap().windows.len(), 2);
}

#[test]
fn an_empty_or_expired_provider_reading_keeps_the_last_values() {
    let mut s = Store::default();
    s.set_usage("claude", vec![w("7d", 31.0, (NOW_S + 86400) * 1000)], NOW_S * 1000);
    s.set_usage("claude", vec![], NOW_S * 1000 + 1);
    s.set_usage("claude", vec![w("5h", 50.0, NOW_S * 1000 - 1)], NOW_S * 1000 + 2);
    s.set_usage("cursor", vec![w("5h", 50.0, (NOW_S + 60) * 1000)], NOW_S * 1000 + 3);
    let u = s.snapshot().usage;
    assert_eq!(u.claude.unwrap().observed_at, NOW_S * 1000);
    assert!(u.codex.is_none());
}

#[test]
fn codex_limits_read_on_demand_use_the_app_server_shape() {
    let mut s = Store::default();
    s.codex_rate_limits(&json!({"primary":{"usedPercent":0,"windowDurationMins":300,"resetsAt":NOW_S + 3600},"secondary":{"usedPercent":12,"windowDurationMins":10080,"resetsAt":NOW_S + 86400}}), NOW_S * 1000);
    let c = s.snapshot().usage.codex.unwrap();
    assert_eq!(c.windows.iter().map(|w| (w.label.as_str(), w.used_percent)).collect::<Vec<_>>(), [("5h", 0.0), ("wk", 12.0)]);
}
