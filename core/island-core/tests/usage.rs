use island_core::protocol::HookMessage;
use island_core::store::Store;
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

#[test]
fn usage_survives_a_restart_and_windows_that_reset_meanwhile_are_dropped() {
    let mut s = Store::default();
    s.handle(
        &statusline(json!({"rate_limits":{
            "five_hour":{"used_percentage":40,"resets_at":NOW_S + 60},
            "seven_day":{"used_percentage":18,"resets_at":NOW_S + 86400}}})),
        NOW_S * 1000,
    );
    let saved = s.usage_to_save().expect("first reading is saved");
    let mut restarted = Store::default();
    restarted.restore_usage(&saved, (NOW_S + 120) * 1000);
    let c = restarted.snapshot().usage.claude.unwrap();
    assert_eq!(c.observed_at, NOW_S * 1000, "the age is the reading's, not the restart's");
    assert_eq!(c.windows.iter().map(|w| w.label.as_str()).collect::<Vec<_>>(), ["7d"]);
    assert_eq!(restarted.usage_to_save(), None, "restoring isn't a new reading");
}

#[test]
fn repeated_status_line_reports_are_saved_only_when_numbers_change_or_five_minutes_pass() {
    let mut s = Store::default();
    let report = |used: u64| statusline(json!({"rate_limits":{"seven_day":{"used_percentage":used,"resets_at":NOW_S + 86400}}}));
    s.handle(&report(18), NOW_S * 1000);
    assert!(s.usage_to_save().is_some());
    s.handle(&report(18), NOW_S * 1000 + 5_000);
    assert_eq!(s.usage_to_save(), None);
    s.handle(&report(19), NOW_S * 1000 + 10_000);
    assert!(s.usage_to_save().is_some());
    s.handle(&report(19), NOW_S * 1000 + 10_000 + 5 * 60 * 1000);
    assert!(s.usage_to_save().is_some());
}

#[test]
fn a_corrupt_usage_file_is_ignored() {
    let mut s = Store::default();
    s.restore_usage("{not json", NOW_S * 1000);
    assert!(s.snapshot().usage.claude.is_none());
}

#[test]
fn codex_limits_read_on_demand_use_the_app_server_shape() {
    let mut s = Store::default();
    s.codex_rate_limits(&json!({"primary":{"usedPercent":0,"windowDurationMins":300,"resetsAt":NOW_S + 3600},"secondary":{"usedPercent":12,"windowDurationMins":10080,"resetsAt":NOW_S + 86400}}), NOW_S * 1000);
    let c = s.snapshot().usage.codex.unwrap();
    assert_eq!(c.windows.iter().map(|w| (w.label.as_str(), w.used_percent)).collect::<Vec<_>>(), [("5h", 0.0), ("wk", 12.0)]);
}

fn get_usage(extra: serde_json::Value) -> serde_json::Value {
    json!({"subscription_type":"max","rate_limits_available":true,"rate_limits":{
        "five_hour":{"utilization":37.0,"resets_at":"2026-10-11T21:20:00+00:00"},
        "seven_day":{"utilization":81.5,"resets_at":"2026-10-12T20:20:00.250Z"},
        "extra_usage":extra}})
}

#[test]
fn claude_limits_read_live_come_from_claude_codes_get_usage_answer() {
    let mut s = Store::default();
    assert!(s.claude_usage(&get_usage(json!(null)), NOW_S * 1000));
    let c = s.snapshot().usage.claude.unwrap();
    assert_eq!(c.observed_at, NOW_S * 1000);
    assert_eq!(
        c.windows.iter().map(|w| (w.label.as_str(), w.used_percent, w.resets_at)).collect::<Vec<_>>(),
        [("5h", 37.0, (NOW_S + 3600) * 1000), ("7d", 81.5, (NOW_S + 86400) * 1000 + 250)]
    );
    assert_eq!(c.credits, None);
}

#[test]
fn credits_show_only_while_they_are_on_and_being_spent() {
    let mut s = Store::default();
    s.claude_usage(&get_usage(json!({"is_enabled":true,"monthly_limit":5000,"used_credits":420,"utilization":8.4,"currency":"EUR"})), NOW_S * 1000);
    let c = s.snapshot().usage.claude.unwrap().credits.unwrap();
    assert_eq!((c.used, c.limit, c.currency.as_str()), (420.0, Some(5000.0), "EUR"));
    for off in [
        json!({"is_enabled":true,"monthly_limit":5000,"used_credits":0,"utilization":0}),
        json!({"is_enabled":false,"monthly_limit":5000,"used_credits":420,"utilization":8.4}),
    ] {
        s.claude_usage(&get_usage(off), NOW_S * 1000);
        assert_eq!(s.snapshot().usage.claude.unwrap().credits, None);
    }
    s.claude_usage(&get_usage(json!({"is_enabled":true,"monthly_limit":null,"used_credits":99,"utilization":null,"currency":null})), NOW_S * 1000);
    let c = s.snapshot().usage.claude.unwrap().credits.unwrap();
    assert_eq!((c.limit, c.currency.as_str()), (None, "USD"));
}

#[test]
fn a_status_line_report_keeps_the_credits_from_the_last_live_read() {
    let mut s = Store::default();
    s.claude_usage(&get_usage(json!({"is_enabled":true,"monthly_limit":5000,"used_credits":420})), NOW_S * 1000);
    s.handle(&statusline(json!({"rate_limits":{"five_hour":{"used_percentage":40,"resets_at":NOW_S + 3600}}})), NOW_S * 1000 + 5);
    let c = s.snapshot().usage.claude.unwrap();
    assert_eq!(c.windows[0].used_percent, 40.0);
    let credits = c.credits.unwrap();
    assert_eq!(credits.used, 420.0);
    assert_eq!(credits.observed_at, NOW_S * 1000, "only a live read refreshes credits");
}

#[test]
fn an_answer_without_plan_limits_changes_nothing() {
    let mut s = Store::default();
    s.claude_usage(&get_usage(json!(null)), NOW_S * 1000);
    assert!(!s.claude_usage(&json!({"subscription_type":null,"rate_limits_available":false,"rate_limits":null}), NOW_S * 1000 + 5));
    assert_eq!(s.snapshot().usage.claude.unwrap().observed_at, NOW_S * 1000);
}

#[test]
fn usage_saved_before_credits_existed_still_restores() {
    let mut s = Store::default();
    s.restore_usage(&format!(r#"{{"claude":{{"observedAt":{n},"windows":[{{"label":"7d","usedPercent":3,"resetsAt":{r}}}]}},"codex":null}}"#,
        n = NOW_S * 1000, r = (NOW_S + 86400) * 1000), NOW_S * 1000);
    assert_eq!(s.snapshot().usage.claude.unwrap().credits, None);
}

#[test]
fn iso_timestamps_parse_with_any_offset_or_fraction() {
    use island_core::store::iso_millis;
    let base = (NOW_S + 3600) * 1000;
    assert_eq!(iso_millis("2026-10-11T21:20:00Z"), Some(base));
    assert_eq!(iso_millis("2026-10-11T21:20:00.5+00:00"), Some(base + 500));
    assert_eq!(iso_millis("2026-10-11T23:20:00+02:00"), Some(base));
    assert_eq!(iso_millis("2026-10-11T16:20:00-0500"), Some(base));
    assert_eq!(iso_millis("2026-10-11T21:20:00.123456Z"), Some(base + 123));
    assert_eq!(iso_millis("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(iso_millis("2024-02-29T00:00:00Z"), Some(1_709_164_800_000));
    for bad in ["", "tomorrow", "2026-10-11", "2026-10-11T21:20:00+2"] {
        assert_eq!(iso_millis(bad), None, "{bad}");
    }
}

#[test]
fn a_change_in_credits_alone_is_saved() {
    let mut s = Store::default();
    let spent = |used: u64| get_usage(json!({"is_enabled":true,"monthly_limit":5000,"used_credits":used}));
    s.claude_usage(&spent(420), NOW_S * 1000);
    assert!(s.usage_to_save().is_some());
    s.claude_usage(&spent(980), NOW_S * 1000 + 60_000);
    assert!(s.usage_to_save().is_some());
}
