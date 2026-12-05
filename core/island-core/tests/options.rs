//! Model menus: parsing what each CLI reports, and fetching it in the background.
// Fake agents here are POSIX shell scripts; Windows covers tool lookup in the platform unit tests.
#![cfg(unix)]
use island_core::options::{parse_choices, parse_claude, parse_codex};
use serde_json::Value;

fn fx(name: &str) -> String {
    format!("{}/../../fixtures/options/{name}", env!("CARGO_MANIFEST_DIR"))
}

fn read(name: &str) -> Value {
    serde_json::from_str(std::fs::read_to_string(fx(name)).unwrap().trim()).unwrap()
}

#[test]
fn claude_initialize_lists_models_with_their_effort_levels() {
    let v = read("claude-initialize.jsonl");
    let m = parse_claude(&v["response"]["response"]);
    let ids: Vec<&str> = m.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["opus", "fable", "claude-haiku-4-5-20251001", "claude-opus-4-6"], "Claude's own \"default\" entry is dropped");
    assert_eq!(m[0].name, "Opus 5.5");
    assert!(m[0].fast && m[0].auto);
    assert!(!m[1].fast);
    assert!(m[2].efforts.is_empty(), "a model without effort support lists no levels");
    assert_eq!(m[3].efforts, ["low", "medium", "high", "max"]);
}

#[test]
fn claude_names_carry_their_version_and_any_cased_default_is_dropped() {
    // Some CLI builds report a bare family ("Opus") as displayName and put "Opus 5.5" in the description,
    // and spell their own default entry "Default".
    let v = read("claude-initialize-short-names.jsonl");
    let m = parse_claude(&v["response"]["response"]);
    let ids: Vec<&str> = m.iter().map(|m| m.id.as_str()).collect();
    assert!(!ids.iter().any(|id| id.eq_ignore_ascii_case("default")), "{ids:?}");
    let names: Vec<&str> = m.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["Opus 5.5", "Fable 5", "Sonnet 5.5", "Haiku 5.5"]);
}

#[test]
fn only_the_newest_model_of_each_claude_family_counts_as_latest() {
    let v = read("claude-initialize.jsonl");
    let models = parse_claude(&v["response"]["response"]);
    let latest: Vec<(&str, bool)> = models.iter().map(|m| (m.id.as_str(), m.latest)).collect();
    // Opus 5.5 beats the pinned Opus 4.6; Haiku 4.5 is the only Haiku listed, so it stays.
    assert_eq!(latest, [("opus", true), ("fable", true), ("claude-haiku-4-5-20251001", true), ("claude-opus-4-6", false)]);
    let v = read("claude-initialize-short-names.jsonl");
    assert!(parse_claude(&v["response"]["response"]).iter().all(|m| m.latest));
    assert!(parse_codex(&read("codex-models.json")).iter().all(|m| m.latest), "one model per family: all latest");
}

#[test]
fn older_codex_generations_of_a_family_go_under_older_models() {
    let models = parse_codex(&read("codex-models-generations.json"));
    let latest: Vec<&str> = models.iter().filter(|m| m.latest).map(|m| m.name.as_str()).collect();
    assert_eq!(latest, ["GPT-6.1 Terra", "GPT-6.1-Sol", "GPT-6-Astra", "GPT-6-Luna"]);
    assert_eq!(models.iter().filter(|m| !m.latest).count(), 4);
    assert_eq!(models[0].description, "Efficient model that excels at visual understanding and computer use.");
}

#[test]
fn claude_descriptions_drop_the_name_and_price() {
    let v = serde_json::json!({"models": [
        {"value": "opus", "displayName": "Opus", "description": "Opus 5.5 · Best for everyday, complex tasks · $4/$20 per Mtok"},
        {"value": "x", "displayName": "X 1"}]});
    let m = parse_claude(&v);
    assert_eq!(m[0].name, "Opus 5.5");
    assert_eq!(m[0].description, "Best for everyday, complex tasks");
    assert_eq!(m[1].description, "");
}

#[test]
fn codex_models_keep_only_listed_ones_with_their_reasoning_levels() {
    let m = parse_codex(&read("codex-models.json"));
    let ids: Vec<&str> = m.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["gpt-6-sol", "gpt-6-luna"], "hidden models are left out");
    assert_eq!(m[0].name, "GPT-6-Sol");
    assert_eq!(m[0].efforts.last().map(String::as_str), Some("ultra"));
    assert_eq!(m[1].efforts.last().map(String::as_str), Some("max"));
    assert!(!m[0].fast && !m[0].auto);
}

use island_core::options::{claude_usage, fetch, fetch_modes, Options};
use island_core::pr::Tools;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn bin(name: &str, scripts: &[(&str, String)]) -> (Tools, PathBuf) {
    let root = std::env::temp_dir().join(format!("island-options-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("bin")).unwrap();
    for (n, body) in scripts {
        let p = root.join("bin").join(n);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    (Tools { dirs: vec![root.join("bin")] }, root)
}

fn settled(opts: &Options, tools: &Tools) -> Value {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let v = opts.get(tools, false);
        if v["claude"]["loading"] == false && v["codex"]["loading"] == false {
            return v;
        }
        assert!(Instant::now() < end, "never settled: {v}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn options_fetch_both_agents_in_the_background_and_cache_them() {
    // The fake claude answers initialize, then keeps running like the real one: the fetch must kill it.
    // After initialize it answers get_settings per model, like the real CLI: Ultracode only for opus.
    let claude = format!(r#"case "$1" in --help) cat '{help}'; exit;; --version) echo '2.1.306 (Claude Code)'; exit;; esac
echo "$@" > "$0.args"
read l
echo "$l" > "$0.in"
echo 'not json'
cat '{}'
while read l; do
  case "$l" in
    *'"model":"opus"'*) avail=true ;;
    *apply_flag_settings*) avail=false ;;
    *get_settings*) id=$(echo "$l" | sed 's/.*"request_id":"\([^"]*\)".*/\1/')
      echo '{{"type":"control_response","response":{{"subtype":"success","request_id":"'$id'","response":{{"applied":{{"ultracodeAvailable":'$avail'}}}}}}}}' ;;
  esac
done
sleep 30"#, fx("claude-initialize.jsonl"), help = fx("claude-help.txt"));
    let codex = format!(r#"case "$1" in exec) cat '{}';; --version) echo 'codex-cli 0.163.0';; *) cat '{}';; esac"#,
        fx("codex-exec-help.txt"), fx("codex-models.json"));
    let (tools, root) = bin("ok", &[("claude", claude), ("codex", codex)]);
    let opts = Options::default();
    assert_eq!(opts.get(&tools, true)["claude"]["loading"], true);
    let v = settled(&opts, &tools);
    assert_eq!(v["claude"]["models"][0]["id"], "opus");
    let ultra: Vec<bool> = v["claude"]["models"].as_array().unwrap().iter().map(|m| m["ultracode"] == true).collect();
    assert_eq!(ultra, [true, false, false, false], "Ultracode only where the CLI says it can take effect");
    assert_eq!(v["codex"]["models"].as_array().unwrap().len(), 2);
    assert!(v["claude"]["error"].is_null());
    let args = std::fs::read_to_string(root.join("bin/claude.args")).unwrap();
    assert!(args.contains("disableAllHooks"), "the probe must not fire the user's hooks: {args}");
    assert!(std::fs::read_to_string(root.join("bin/claude.in")).unwrap().contains("\"initialize\""));
    assert_eq!(opts.get(&tools, true)["claude"]["loading"], false, "a fresh cache starts no new fetch");
    assert_eq!(v["claude"]["modes"], serde_json::json!(["acceptEdits", "auto", "bypassPermissions", "plan"]),
        "modes that would block on a prompt the island can't answer are left out");
    assert_eq!(v["codex"]["modes"], serde_json::json!(["read-only", "workspace-write", "danger-full-access"]));
    assert_eq!(v["claude"]["version"], "2.1.306");
    assert_eq!(v["codex"]["version"], "0.163.0");
    assert!(v["claude"]["checked"].as_u64().is_some());
}

#[test]
fn an_updated_cli_is_asked_again_without_waiting_out_the_cache() {
    let codex = format!("cat '{}'", fx("codex-models.json"));
    let (tools, root) = bin("update", &[("codex", codex)]);
    let opts = Options::default();
    opts.get(&tools, true);
    settled(&opts, &tools);
    assert_eq!(opts.get(&tools, true)["codex"]["loading"], false, "same install, fresh list: no fetch");
    assert_eq!(opts.fetch(&tools, false, true)["codex"]["loading"], true, "Check now fetches a fresh list again");
    settled(&opts, &tools);
    // A self-update replaces the binary: its modified time moves.
    let p = root.join("bin/codex");
    let later = std::time::SystemTime::now() + Duration::from_secs(60);
    std::fs::File::options().write(true).open(&p).unwrap().set_modified(later).unwrap();
    assert_eq!(opts.get(&tools, true)["codex"]["loading"], true, "a changed install is fetched again");
}

#[test]
fn modes_come_from_each_clis_help_in_its_own_order() {
    let claude = std::fs::read_to_string(fx("claude-help.txt")).unwrap();
    assert_eq!(parse_choices(&claude, "--permission-mode <"), ["acceptEdits", "auto", "bypassPermissions", "manual", "dontAsk", "plan"]);
    let codex = std::fs::read_to_string(fx("codex-exec-help.txt")).unwrap();
    assert_eq!(parse_choices(&codex, "--sandbox <"), ["read-only", "workspace-write", "danger-full-access"]);
    assert!(parse_choices(&claude, "--no-such-flag <").is_empty());
    // An option without choices never borrows the next option's list.
    let help = "  --model <model>   Model for the session\n  --permission-mode <mode>  (choices: \"a\", \"b\")";
    assert!(parse_choices(help, "--model <").is_empty());
}

#[test]
fn a_cli_whose_help_lists_no_modes_reports_none() {
    let (tools, _) = bin("no-modes", &[("claude", "echo 'Usage: claude [options]'".to_string())]);
    assert!(fetch_modes(&tools, "claude").is_empty());
}

#[test]
fn a_missing_cli_reports_an_error_and_is_retried_on_the_next_refresh() {
    let (tools, _) = bin("missing", &[]);
    let opts = Options::default();
    opts.get(&tools, true);
    let v = settled(&opts, &tools);
    assert!(v["codex"]["models"].as_array().unwrap().is_empty());
    assert!(v["codex"]["error"].as_str().unwrap().contains("codex"));
    assert_eq!(opts.get(&tools, true)["codex"]["loading"], true, "a failed fetch is not cached for an hour");
}

#[test]
fn a_probe_that_never_answers_is_killed_at_the_timeout() {
    let (tools, _) = bin("hang", &[("claude", "sleep 30".to_string())]);
    let start = Instant::now();
    let err = fetch(&tools, "claude", Duration::from_millis(300)).unwrap_err();
    assert!(start.elapsed() < Duration::from_secs(5), "took {:?}", start.elapsed());
    assert!(err.contains("too long"), "{err}");
}

#[test]
fn with_two_installs_the_newest_version_wins_whatever_the_search_order() {
    let (old, old_root) = bin("old-cli", &[("claude", "echo '2.1.185 (Claude Code)'".to_string())]);
    let (new, new_root) = bin("new-cli", &[("claude", "echo '2.1.299 (Claude Code)'".to_string())]);
    let tools = Tools { dirs: [old.dirs, new.dirs].concat() };
    assert_eq!(tools.find("claude"), Some(new_root.join("bin/claude")));
    // A copy that can't report a version never beats one that can.
    let (odd, _) = bin("odd-cli", &[("claude", "echo nonsense".to_string())]);
    let tools = Tools { dirs: [odd.dirs, vec![old_root.join("bin")]].concat() };
    assert_eq!(tools.find("claude"), Some(old_root.join("bin/claude")));
}

#[test]
fn git_and_gh_keep_search_order_and_never_run_version() {
    // Both copies would hang on --version; search order must answer without running either.
    let (a, a_root) = bin("git-a", &[("git", "sleep 30".to_string())]);
    let (b, _) = bin("git-b", &[("git", "sleep 30".to_string())]);
    let start = Instant::now();
    assert_eq!(Tools { dirs: [a.dirs, b.dirs].concat() }.find("git"), Some(a_root.join("bin/git")));
    assert!(start.elapsed() < Duration::from_secs(1));
}

#[test]
fn a_family_is_every_word_but_the_version() {
    let v: Value = serde_json::json!({"models": [
        {"value": "a", "displayName": "Claude Opus 5.5"}, {"value": "b", "displayName": "Claude Sonnet 5.5"},
        {"value": "c", "displayName": "Claude Opus 4.6"}]});
    let latest: Vec<bool> = parse_claude(&v).iter().map(|m| m.latest).collect();
    assert_eq!(latest, [true, true, false]);
    let v: Value = serde_json::json!({"models": [
        {"value": "a", "displayName": "Opus 5.5 1M"}, {"value": "b", "displayName": "Sonnet 5.4 1M"}]});
    assert!(parse_claude(&v).iter().all(|m| m.latest), "a shared qualifier doesn't make one family");
}

#[test]
fn a_cli_without_get_settings_still_lists_its_models_without_ultracode() {
    // An older CLI answers get_settings with an error (and then waits for input, as the real one does).
    let claude = format!(r#"read l
cat '{}'
while read l; do
  case "$l" in
    *get_settings*) id=$(echo "$l" | sed 's/.*"request_id":"\([^"]*\)".*/\1/')
      echo '{{"type":"control_response","response":{{"subtype":"error","request_id":"'$id'","error":"Unsupported control request subtype: get_settings"}}}}' ;;
  esac
done"#, fx("claude-initialize.jsonl"));
    let (tools, _) = bin("no-get-settings", &[("claude", claude)]);
    let start = Instant::now();
    let models = fetch(&tools, "claude", Duration::from_secs(5)).unwrap();
    assert!(start.elapsed() < Duration::from_secs(2), "no waiting for an answer that never comes");
    assert_eq!(models.len(), 4);
    assert!(models.iter().all(|m| !m.ultracode));
}

#[test]
fn the_desktop_apps_bundled_codex_joins_the_search_after_the_users_own() {
    let dirs = Tools::standard(std::path::Path::new("/Users/x")).dirs;
    let at = |d: &str| dirs.iter().position(|p| p == std::path::Path::new(d)).unwrap_or_else(|| panic!("{d} missing: {dirs:?}"));
    let chatgpt = at("/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin");
    assert!(at("/Users/x/.local/bin") < chatgpt && chatgpt < at("/usr/bin"));
}

#[test]
fn an_alpha_build_still_races_on_its_version_number() {
    let (old, _) = bin("codex-old", &[("codex", "echo 'codex-cli 0.163.0'".to_string())]);
    let (new, new_root) = bin("codex-alpha", &[("codex", "echo 'codex-cli 0.169.0-alpha.11.1'".to_string())]);
    let tools = Tools { dirs: [old.dirs, new.dirs].concat() };
    assert_eq!(tools.find("codex"), Some(new_root.join("bin/codex")));
    let (stable, stable_root) = bin("codex-stable", &[("codex", "echo 'codex-cli 0.169.0'".to_string())]);
    let (alpha, _) = bin("codex-alpha2", &[("codex", "echo 'codex-cli 0.169.0-alpha.11.1'".to_string())]);
    let tools = Tools { dirs: [alpha.dirs, stable.dirs].concat() };
    assert_eq!(tools.find("codex"), Some(stable_root.join("bin/codex")), "a release beats its own prerelease");
}

#[test]
fn claude_usage_asks_claude_code_without_hooks_or_a_saved_session() {
    // Answers initialize and get_usage, then keeps running like the real CLI: the read must kill it.
    let claude = r#"echo "$@" > "$0.args"
read init; read ask
echo "$ask" > "$0.in"
echo '{"type":"control_response","response":{"subtype":"success","request_id":"island-init","response":{"account":{"tokenSource":"claude.ai","subscriptionType":"max"}}}}'
echo '{"type":"control_response","response":{"subtype":"success","request_id":"island-usage","response":{"subscription_type":"max","rate_limits":{"five_hour":{"utilization":12,"resets_at":"2099-01-01T00:00:00Z"}}}}}'
sleep 30"#;
    let (tools, root) = bin("usage", &[("claude", claude.to_string())]);
    let start = Instant::now();
    let r = claude_usage(&tools).unwrap();
    assert!(start.elapsed() < Duration::from_secs(5), "returned once answered");
    assert_eq!(r["account"]["tokenSource"], "claude.ai");
    assert_eq!(r["usage"]["rate_limits"]["five_hour"]["utilization"], 12);
    let args = std::fs::read_to_string(root.join("bin/claude.args")).unwrap();
    assert!(args.contains("disableAllHooks") && args.contains("--no-session-persistence"), "{args}");
    let asked: Value = serde_json::from_str(&std::fs::read_to_string(root.join("bin/claude.in")).unwrap()).unwrap();
    assert_eq!(asked["request"], serde_json::json!({"subtype": "get_usage", "skip_behaviors": true}));
}

#[test]
fn claude_usage_reports_a_refusal() {
    let claude = r#"read init; read ask
echo '{"type":"control_response","response":{"subtype":"error","request_id":"island-usage","error":"Unknown subtype get_usage"}}'
sleep 30"#;
    let (tools, _) = bin("usage-refused", &[("claude", claude.to_string())]);
    assert_eq!(claude_usage(&tools).unwrap_err(), "Unknown subtype get_usage");
}
