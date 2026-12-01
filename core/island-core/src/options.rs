//! Model menus for the composer: what each installed CLI says it can run.
use crate::pr::Tools;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ModelOption {
    /// The value passed to `--model` / `-m`.
    pub id: String,
    pub name: String,
    /// Effort or reasoning levels this model accepts, lowest first; empty when it takes none.
    pub efforts: Vec<String>,
    /// Claude: the model supports `--permission-mode auto`.
    pub auto: bool,
    /// Claude: the model supports fast mode.
    pub fast: bool,
    /// The newest of its family ("Opus 5.5" over a pinned "Opus 4.6"); older ones go in a submenu.
    pub latest: bool,
    /// Claude: Ultracode can take effect with this model in an island chat (the CLI's `ultracodeAvailable`).
    pub ultracode: bool,
    /// What the CLI says the model is for ("Best for everyday, complex tasks"); empty when it says nothing.
    pub description: String,
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_string)).collect()
}

/// A model's label with its version: some CLI builds report a bare family ("Opus") as `displayName`
/// and lead the description with the versioned name ("Opus 5.5 · Best for…").
fn claude_name(m: &Value, id: &str) -> String {
    let name = m["displayName"].as_str().unwrap_or(id);
    let lead = m["description"].as_str().and_then(|d| d.split(" · ").next()).unwrap_or_default();
    if lead.len() > name.len() && lead.starts_with(name) { lead.into() } else { name.into() }
}

/// "Opus 5.5 · Best for everyday, complex tasks · $4/$20 per Mtok" -> "Best for everyday, complex tasks":
/// the part that isn't the name or the price.
fn claude_description(m: &Value, name: &str) -> String {
    let d = m["description"].as_str().unwrap_or_default();
    d.split(" · ").map(str::trim)
        .find(|p| !p.is_empty() && !name.starts_with(p) && !p.starts_with(name) && !p.contains('$'))
        .unwrap_or_default().into()
}

/// Models from Claude Code's `initialize` control response, minus its own default entry
/// (the composer has its own Default, which passes no flag).
pub fn parse_claude(response: &Value) -> Vec<ModelOption> {
    let models = response["models"].as_array().into_iter().flatten()
        .filter_map(|m| {
            let id = m["value"].as_str().filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("default"))?;
            let name = claude_name(m, id);
            Some(ModelOption {
                id: id.into(),
                description: claude_description(m, &name),
                name,
                efforts: strings(&m["supportedEffortLevels"]),
                auto: m["supportsAutoMode"] == true,
                fast: m["supportsFastMode"] == true,
                latest: true,
                ultracode: false,
            })
        })
        .collect();
    mark_latest(models)
}

/// "Opus 5.5" -> ("Opus", [5, 5]) and "GPT-6.1 Terra" -> ("GPT Terra", [6, 1]): the family is every word but
/// the version, so "GPT-5.6-Terra" is still a GPT Terra and "Opus 5.5 1M" stays apart from "Sonnet 5.5 1M".
/// A name without a version yields None and always counts as latest.
fn family_version(name: &str) -> Option<(String, Vec<u32>)> {
    let words: Vec<&str> = name.split(|c: char| c.is_whitespace() || c == '-').filter(|w| !w.is_empty()).collect();
    let version = |w: &str| w.split('.').map(|n| n.parse().ok()).collect::<Option<Vec<u32>>>();
    let v = words.iter().find_map(|w| version(w))?;
    let family = words.iter().filter(|w| version(w).is_none()).copied().collect::<Vec<_>>().join(" ");
    Some((family, v))
}

fn mark_latest(mut models: Vec<ModelOption>) -> Vec<ModelOption> {
    let versions: Vec<_> = models.iter().map(|m| family_version(&m.name)).collect();
    for (i, m) in models.iter_mut().enumerate() {
        if let Some((family, v)) = &versions[i] {
            m.latest = !versions.iter().flatten().any(|(f, other)| f == family && other > v);
        }
    }
    models
}

/// Models from `codex debug models` that Codex itself shows in its picker; a family's older generations
/// ("GPT-5.6-Terra" beside "GPT-6.1 Terra") go under Older models.
pub fn parse_codex(v: &Value) -> Vec<ModelOption> {
    let models = v["models"].as_array().into_iter().flatten()
        .filter(|m| m["visibility"] == "list")
        .filter_map(|m| {
            let id = m["slug"].as_str().filter(|s| !s.is_empty())?;
            Some(ModelOption {
                id: id.into(),
                name: m["display_name"].as_str().unwrap_or(id).into(),
                efforts: m["supported_reasoning_levels"].as_array().into_iter().flatten()
                    .filter_map(|l| l["effort"].as_str().map(str::to_string)).collect(),
                auto: false,
                fast: false,
                latest: true,
                ultracode: false,
                description: m["description"].as_str().unwrap_or_default().into(),
            })
        })
        .collect();
    mark_latest(models)
}

/// The quoted or comma-separated choices a CLI's `--help` lists for one option, in its order:
/// Claude prints `(choices: "acceptEdits", "auto", …)` and Codex `[possible values: read-only, …]`,
/// either of which can wrap onto following lines. Empty when the option isn't there.
pub fn parse_choices(help: &str, option: &str) -> Vec<String> {
    let Some(at) = help.find(option) else { return vec![] };
    let rest = &help[at..];
    let open = ["(choices:", "[possible values:"].iter().filter_map(|m| rest.find(m).map(|i| (i, m.len()))).min();
    // The list must belong to this option, not a later one: no other option starts in between.
    let Some((i, len)) = open.filter(|(i, _)| !rest[option.len()..*i].contains("\n  -")) else { return vec![] };
    let body = &rest[i + len..];
    let body = &body[..body.find([')', ']']).unwrap_or(body.len())];
    body.split(',').map(|c| c.trim().trim_matches('"').to_string())
        .filter(|c| !c.is_empty() && c.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_'))
        .collect()
}

const AGENTS: [&str; 2] = ["claude", "codex"];
/// A list older than this is fetched again the next time a picker opens. Models ship often; the probe is cheap.
const STALE: Duration = Duration::from_secs(15 * 60);
const TIMEOUT: Duration = Duration::from_secs(20);
/// `--help` and `--version` answer at once; a CLI that doesn't is treated as reporting nothing.
const QUICK: Duration = Duration::from_secs(5);

/// Run `agent args` and hand its stdout and stdin to `read`; the process group is killed afterwards
/// (Claude keeps waiting for more input) or at `timeout`.
fn run<T: Send + 'static>(tools: &Tools, agent: &str, args: &[&str], timeout: Duration,
       read: fn(BufReader<ChildStdout>, ChildStdin) -> Result<T, String>) -> Result<T, String> {
    let bin = tools.find(agent).ok_or_else(|| format!("Could not find {agent} on this Mac."))?;
    let mut command = Command::new(&bin);
    command.args(args).current_dir(std::env::temp_dir())
        .env("PATH", crate::pr::search_path(&bin))
        // Inherited from a Claude Code session (the island started from one): bare mode skips the CLI's sign-in.
        .env_remove("CLAUDE_CODE_SIMPLE").env_remove("CLAUDECODE")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let (mut child, group) = crate::platform::process::spawn(&mut command).map_err(|e| e.to_string())?;
    let (out, input) = (BufReader::new(child.stdout.take().unwrap()), child.stdin.take().unwrap());
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || { let _ = tx.send(read(out, input)); });
    let r = rx.recv_timeout(timeout).unwrap_or_else(|_| Err(format!("{agent} took too long to answer.")));
    // Fall back to the direct child if the platform cannot terminate the group.
    if let Err(group_error) = group.terminate(true) {
        if let Err(child_error) = child.kill() {
            if !child.try_wait().is_ok_and(|status| status.is_some()) {
                return Err(format!("Could not stop {agent}: {group_error}; {child_error}"));
            }
        }
    }
    let _ = child.wait();
    r
}

fn control(id: &str, request: Value) -> String {
    json!({"type": "control_request", "request_id": id, "request": request}).to_string() + "\n"
}

/// The models from `initialize`, then, per model, whether Ultracode can take effect: switch the probe
/// session to it and read `get_settings` (the CLI asks hosts to offer Ultracode only while that holds).
fn read_claude(out: BufReader<ChildStdout>, mut input: ChildStdin) -> Result<Vec<ModelOption>, String> {
    input.write_all(control("island-options", json!({"subtype": "initialize"})).as_bytes()).map_err(|e| e.to_string())?;
    let mut lines = out.lines().map_while(Result::ok).filter_map(|l| serde_json::from_str::<Value>(&l).ok())
        .filter(|v| v["type"] == "control_response");
    let v = lines.next().ok_or("Claude Code exited without listing its models.")?;
    if v["response"]["subtype"] != "success" {
        return Err(v["response"]["error"].as_str().unwrap_or("Claude Code refused to list its models.").into());
    }
    let mut models = parse_claude(&v["response"]["response"]);
    for (i, m) in models.iter_mut().enumerate() {
        let id = format!("island-settings-{i}");
        let ask = control("island-model", json!({"subtype": "apply_flag_settings", "settings": {"model": m.id}}))
            + &control(&id, json!({"subtype": "get_settings"}));
        if input.write_all(ask.as_bytes()).is_err() {
            break;
        }
        // Answered by id, success or not: a CLI without get_settings says so instead of leaving us waiting.
        let Some(r) = lines.find(|v| v["response"]["request_id"] == id.as_str()) else { break };
        let applied = &r["response"]["response"]["applied"];
        if applied.is_null() {
            break; // no Ultracode report from this CLI: the rest stay unavailable
        }
        m.ultracode = applied["ultracodeAvailable"] == true;
    }
    Ok(models)
}

fn read_codex(mut out: BufReader<ChildStdout>, _: ChildStdin) -> Result<Vec<ModelOption>, String> {
    let mut s = String::new();
    out.read_to_string(&mut s).map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&s).map_err(|_| "Codex printed an unexpected model list.".to_string())?;
    Ok(parse_codex(&v))
}

fn read_text(mut out: BufReader<ChildStdout>, input: ChildStdin) -> Result<String, String> {
    drop(input); // nothing to say: a CLI that reads stdin sees it closed
    let mut s = String::new();
    out.read_to_string(&mut s).map_err(|e| e.to_string())?;
    Ok(s)
}

/// Ask an installed CLI which models it can run.
pub fn fetch(tools: &Tools, agent: &str, timeout: Duration) -> Result<Vec<ModelOption>, String> {
    match agent {
        "claude" => run(tools, "claude", &["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
            "--settings", "{\"disableAllHooks\":true}"], timeout, read_claude),
        "codex" => run(tools, "codex", &["debug", "models"], timeout, read_codex),
        other => Err(format!("Unknown agent {other}")),
    }
}

/// The plan's limits, asked of Claude Code itself (`get_usage`), which reads its own sign-in and the
/// claude.ai usage endpoint. No model is called and no session is kept. `{"account": .., "usage": ..}`.
pub fn claude_usage(tools: &Tools) -> Result<Value, String> {
    run(tools, "claude", &["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
        "--settings", "{\"disableAllHooks\":true}", "--strict-mcp-config", "--no-session-persistence"], TIMEOUT, read_usage)
}

fn read_usage(out: BufReader<ChildStdout>, mut input: ChildStdin) -> Result<Value, String> {
    let ask = control("island-init", json!({"subtype": "initialize"}))
        + &control("island-usage", json!({"subtype": "get_usage", "skip_behaviors": true}));
    input.write_all(ask.as_bytes()).map_err(|e| e.to_string())?;
    let mut account = Value::Null;
    for v in out.lines().map_while(Result::ok).filter_map(|l| serde_json::from_str::<Value>(&l).ok()) {
        let r = &v["response"];
        match r["request_id"].as_str() {
            Some("island-init") => account = r["response"]["account"].clone(),
            Some("island-usage") if r["subtype"] == "success" => return Ok(json!({"account": account, "usage": r["response"]})),
            Some("island-usage") => return Err(r["error"].as_str().unwrap_or("Claude Code couldn't read usage.").into()),
            _ => {}
        }
    }
    Err("Claude Code exited without reporting usage.".into())
}

/// Claude modes that ask before each tool. An island turn runs headless and can't answer those prompts,
/// so tools would quietly be denied (D4): `manual` and its old name `default`, and `dontAsk`.
const UNSERVED: [&str; 3] = ["manual", "default", "dontAsk"];

/// Whether an island chat can run `agent` in `mode`. A mode the island has never heard of is allowed:
/// the CLI listed it, and a turn it can't serve says so in the conversation.
pub fn servable(agent: &str, mode: &str) -> bool {
    agent != "claude" || !UNSERVED.contains(&mode)
}

/// The modes the installed CLI accepts and an island chat can run, in the CLI's own order, read from its
/// `--help`: Claude's permission modes, Codex's sandboxes. Empty when the help doesn't list them; the
/// island then keeps its own list.
pub fn fetch_modes(tools: &Tools, agent: &str) -> Vec<String> {
    let (args, option): (&[&str], _) = match agent {
        "claude" => (&["--help"], "--permission-mode <"),
        "codex" => (&["exec", "--help"], "--sandbox <"),
        _ => return vec![],
    };
    let modes = run(tools, agent, args, QUICK, read_text).map(|h| parse_choices(&h, option)).unwrap_or_default();
    modes.into_iter().filter(|m| servable(agent, m)).collect()
}

/// "2.1.306 (Claude Code)" or "codex-cli 0.163.0" -> the version number.
pub fn fetch_version(tools: &Tools, agent: &str) -> Option<String> {
    let out = run(tools, agent, &["--version"], QUICK, read_text).ok()?;
    out.split_whitespace().find(|w| w.starts_with(|c: char| c.is_ascii_digit())).map(str::to_string)
}

/// Which install a list came from: a self-update or a switch to another copy changes it, and the
/// next refresh fetches again instead of waiting out the cache.
fn install(tools: &Tools, agent: &str) -> Option<(std::path::PathBuf, Option<std::time::SystemTime>)> {
    let bin = tools.find(agent)?;
    let modified = std::fs::metadata(&bin).and_then(|m| m.modified()).ok();
    Some((bin, modified))
}

#[derive(Default)]
struct Cached {
    models: Vec<ModelOption>,
    modes: Vec<String>,
    version: Option<String>,
    error: Option<String>,
    /// Set only by a successful fetch, so a failure is retried on the next refresh.
    fetched: Option<Instant>,
    /// The install `fetched` describes.
    install: Option<(std::path::PathBuf, Option<std::time::SystemTime>)>,
    loading: bool,
}

/// Each agent's last model list, refreshed in the background.
#[derive(Clone, Default)]
pub struct Options(Arc<Mutex<HashMap<&'static str, Cached>>>);

impl Options {
    /// The cached menus; with `refresh`, a missing or stale list, or one from an install that has since
    /// changed, starts one background fetch. `checked` is how many seconds ago the list was read.
    pub fn get(&self, tools: &Tools, refresh: bool) -> Value {
        self.fetch(tools, refresh, false)
    }

    /// As `get`; with `force`, fetches again even when the list is fresh (the picker's Check now).
    pub fn fetch(&self, tools: &Tools, refresh: bool, force: bool) -> Value {
        let refresh = refresh || force;
        // Looked up before locking: finding the newest of two installs can run each one's --version.
        let installs: Vec<_> = AGENTS.iter().map(|a| if refresh { install(tools, a) } else { None }).collect();
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = json!({});
        for (agent, now) in AGENTS.into_iter().zip(installs) {
            let c = g.entry(agent).or_default();
            let stale = force || c.fetched.map_or(true, |t| t.elapsed() > STALE) || (now.is_some() && now != c.install);
            if refresh && !c.loading && stale {
                c.loading = true;
                let (cache, tools) = (self.0.clone(), tools.clone());
                std::thread::spawn(move || {
                    let r = fetch(&tools, agent, TIMEOUT);
                    let (modes, version) = if r.is_ok() { (fetch_modes(&tools, agent), fetch_version(&tools, agent)) } else { (vec![], None) };
                    let mut g = cache.lock().unwrap_or_else(|e| e.into_inner());
                    let c = g.entry(agent).or_default();
                    c.loading = false;
                    match r {
                        Ok(m) => {
                            c.models = m;
                            c.modes = modes;
                            c.version = version;
                            c.error = None;
                            c.fetched = Some(Instant::now());
                            c.install = install(&tools, agent);
                        }
                        Err(e) => c.error = Some(e),
                    }
                });
            }
            out[agent] = json!({"models": c.models, "modes": c.modes, "version": c.version, "error": c.error,
                "loading": c.loading, "checked": c.fetched.map(|t| t.elapsed().as_secs())});
        }
        out
    }
}
