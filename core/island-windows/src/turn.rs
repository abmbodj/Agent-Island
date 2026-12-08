//! A chat turn's choices from the composer: the model, its effort and fast mode, from the menus the
//! installed CLI lists (`chatOptions`), and the permission mode. Mirrors macOS `TurnSettings`.
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct ModelOption {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub efforts: Vec<String>,
    #[serde(default)]
    pub auto: bool,
    #[serde(default)]
    pub fast: bool,
    /// Claude: Ultracode can take effect with this model (the CLI's `ultracodeAvailable`).
    #[serde(default)]
    pub ultracode: bool,
    /// The current generation; older ones fold under "Older models" in the picker.
    #[serde(default)]
    pub latest: bool,
    /// One line the CLI gives about the model, shown beside its name.
    #[serde(default)]
    pub description: String,
}

/// One agent's menus from `chatOptions`; `loading` while the core is still asking the CLI.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct AgentOptions {
    #[serde(default)]
    pub models: Vec<ModelOption>,
    #[serde(default)]
    pub loading: bool,
    /// The modes the installed CLI accepts, in its order; empty when its help didn't list them.
    #[serde(default)]
    pub modes: Option<Vec<String>>,
    /// The installed CLI's version, as of the last read.
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    /// Seconds since the core last read these lists; none before the first successful read.
    #[serde(default)]
    pub checked: Option<u64>,
}

/// What the next turn asks for; empty strings and `false` are the CLI's own default.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Turn {
    pub model: String,
    pub effort: String,
    pub mode: String,
    pub fast: bool,
    pub ultracode: bool,
}

const ORDER: [&str; 7] = ["minimal", "low", "medium", "high", "xhigh", "max", "ultra"];

fn rank(e: &str) -> usize {
    ORDER.iter().position(|o| *o == e).unwrap_or(ORDER.len())
}

pub fn effort_label(e: &str) -> String {
    match e {
        "" => "Default effort".into(),
        "xhigh" => "Extra high".into(),
        _ => e[..1].to_uppercase() + &e[1..],
    }
}

/// A permission mode (Claude) or sandbox (Codex) as the picker shows it. Mirrors macOS `ModeInfo`.
#[derive(Clone, Debug, PartialEq)]
pub struct ModeInfo {
    pub id: String,
    pub name: String,
    /// A Segoe MDL2 Assets glyph standing in for the macOS SF Symbol.
    pub icon: char,
    /// One line on what the mode lets the agent do.
    pub detail: String,
}

// ponytail: names mirror macOS TurnLabels and Settings::caption in island-core; keep all three in step.
const KNOWN: [(&str, &str, char, &str); 7] = [
    ("plan", "Plan", '\u{E9D5}', "Writes a plan to review; changes nothing"),
    ("acceptEdits", "Accept edits", '\u{E70F}', "Edits files without asking"),
    ("auto", "Auto", '\u{E734}', "Runs what a safety check approves"),
    ("bypassPermissions", "Bypass permissions", '\u{E7BA}', "Runs every tool without asking"),
    ("read-only", "Read-only", '\u{E890}', "Reads files; changes nothing"),
    ("workspace-write", "Workspace write", '\u{E8B7}', "Edits inside the working folder"),
    ("danger-full-access", "Full access", '\u{E7BA}', "No sandbox: any file, any network"),
];

/// A mode by id. One the island hasn't met yet (a CLI release added it) still gets a readable name:
/// "dontAsk" reads "Dont ask", "full-auto" "Full auto", "autoQA" "Auto QA".
pub fn mode_info(id: &str) -> ModeInfo {
    if id.is_empty() {
        return ModeInfo { id: String::new(), name: "Default".into(), icon: '\u{E713}', detail: "Your Claude Code setting".into() };
    }
    if let Some((id, name, icon, detail)) = KNOWN.iter().find(|k| k.0 == id) {
        return ModeInfo { id: id.to_string(), name: name.to_string(), icon: *icon, detail: detail.to_string() };
    }
    let mut words = String::new();
    let mut previous: Option<char> = None;
    for c in id.chars() {
        if c == '-' || c == '_' {
            words.push(' ');
        } else if c.is_uppercase() && previous.is_some_and(char::is_lowercase) {
            words.push(' ');
            words.push(c);
        } else {
            words.push(c);
        }
        previous = Some(c);
    }
    // A lone capital starting a word reads lowercase ("Dont ask"); an acronym keeps its capitals.
    let words: Vec<String> = words
        .split(' ')
        .filter(|w| !w.is_empty())
        .map(|w| if w.chars().count() > 1 && w.chars().skip(1).all(char::is_lowercase) { w.to_lowercase() } else { w.to_string() })
        .collect();
    let words = words.join(" ");
    let mut chars = words.chars();
    let name = chars.next().map(|c| c.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default();
    ModeInfo { id: id.to_string(), name, icon: '\u{EA3A}', detail: "New in this version".into() }
}

/// The modes to offer, in the installed CLI's order; Claude's list starts with Default. Without a list
/// from the CLI, the island's own stands in.
pub fn modes(agent: &str, o: &AgentOptions) -> Vec<ModeInfo> {
    let fallback: &[&str] = if agent == "codex" { &["read-only", "workspace-write", "danger-full-access"] } else { &["plan", "acceptEdits", "auto", "bypassPermissions"] };
    let ids: Vec<String> = match &o.modes {
        Some(live) if !live.is_empty() => live.clone(),
        _ => fallback.iter().map(|s| s.to_string()).collect(),
    };
    let lead = if agent == "codex" { None } else { Some(mode_info("")) };
    lead.into_iter().chain(ids.iter().map(|id| mode_info(id))).collect()
}

/// "checked just now", "checked 4 min ago": how fresh the lists are.
pub fn checked(secs: u64) -> String {
    match secs {
        0..60 => "checked just now".into(),
        60..3600 => format!("checked {} min ago", secs / 60),
        _ => format!("checked {} h ago", secs / 3600),
    }
}

impl Turn {
    pub fn chosen<'a>(&self, o: &'a AgentOptions) -> Option<&'a ModelOption> {
        o.models.iter().find(|m| m.id == self.model)
    }

    /// The mode the next turn runs in: Codex runs workspace-write when none is chosen.
    pub fn mode_id(&self, agent: &str) -> String {
        if self.mode.is_empty() && agent == "codex" { "workspace-write".into() } else { self.mode.clone() }
    }

    pub fn model_label(&self, o: &AgentOptions) -> String {
        self.chosen(o).map_or_else(|| "Default model".into(), |m| m.name.clone())
    }

    /// Levels the chosen model takes; with Default, every level the CLI's models know.
    pub fn efforts(&self, o: &AgentOptions) -> Vec<String> {
        if let Some(m) = self.chosen(o) {
            return m.efforts.clone();
        }
        let mut all: Vec<String> = o.models.iter().flat_map(|m| m.efforts.iter().cloned()).collect();
        all.sort_by_key(|e| rank(e));
        all.dedup();
        all
    }

    /// Whether the chosen model offers fast mode (Claude only).
    pub fn fast_offered(&self, o: &AgentOptions) -> bool {
        self.chosen(o).is_some_and(|m| m.fast)
    }

    /// Whether the chosen model can run Ultracode (Claude only).
    pub fn ultracode_offered(&self, o: &AgentOptions) -> bool {
        self.chosen(o).is_some_and(|m| m.ultracode)
    }

    /// Default, then each listed model, then back to Default; the other choices are fitted after.
    pub fn next_model(&mut self, o: &AgentOptions) {
        let at = o.models.iter().position(|m| m.id == self.model);
        self.model = match at {
            None => o.models.first().map(|m| m.id.clone()).unwrap_or_default(),
            Some(i) => o.models.get(i + 1).map(|m| m.id.clone()).unwrap_or_default(),
        };
        self.fit(o);
    }

    /// Default, then each level the model takes, lowest first.
    pub fn next_effort(&mut self, o: &AgentOptions) {
        let levels = self.efforts(o);
        let at = levels.iter().position(|e| *e == self.effort);
        self.effort = match at {
            None => levels.first().cloned().unwrap_or_default(),
            Some(i) => levels.get(i + 1).cloned().unwrap_or_default(),
        };
    }

    /// Fit the choices to what the CLI lists: an unlisted model goes back to Default, effort snaps down
    /// to the highest level the model takes, and Auto and Fast drop when the model lacks them. An empty
    /// list (still loading, or the CLI failed) keeps the choices as they are.
    pub fn fit(&mut self, o: &AgentOptions) {
        if o.models.is_empty() {
            return;
        }
        if self.chosen(o).is_none() {
            self.model.clear();
        }
        let levels = self.efforts(o);
        if !self.effort.is_empty() && !levels.contains(&self.effort) {
            let r = rank(&self.effort);
            self.effort = levels.iter().rfind(|e| rank(e) < r).cloned().unwrap_or_default();
        }
        let m = self.chosen(o);
        if self.mode == "auto" && m.is_some_and(|m| !m.auto) {
            self.mode.clear();
        }
        if self.fast && !m.is_some_and(|m| m.fast) {
            self.fast = false;
        }
        if self.ultracode && !m.is_some_and(|m| m.ultracode) {
            self.ultracode = false;
        }
    }

    /// The `settings` for `chatStart` and `chatSend`; null when everything is the default.
    pub fn settings(&self, o: &AgentOptions) -> Value {
        if *self == Turn::default() {
            return Value::Null;
        }
        let some = |s: &str| (!s.is_empty()).then(|| s.to_string());
        json!({"model": some(&self.model), "effort": some(&self.effort), "mode": some(&self.mode), "fast": self.fast,
            "ultracode": self.ultracode, "name": self.chosen(o).map(|m| m.name.clone())})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options() -> AgentOptions {
        let m = |id: &str, name: &str, efforts: &[&str], auto, fast| ModelOption {
            id: id.into(),
            name: name.into(),
            efforts: efforts.iter().map(|e| e.to_string()).collect(),
            auto,
            fast,
            ultracode: fast,
            ..Default::default()
        };
        AgentOptions { models: vec![m("opus", "Opus 5.5", &["low", "medium", "high", "xhigh", "max"], true, true), m("old", "Opus 4.6", &["low", "medium", "high", "max"], false, false)], ..Default::default() }
    }

    #[test]
    fn cycles_models_through_default() {
        let o = options();
        let mut t = Turn::default();
        t.next_model(&o);
        assert_eq!(t.model_label(&o), "Opus 5.5");
        t.next_model(&o);
        assert_eq!(t.model, "old");
        t.next_model(&o);
        assert_eq!(t.model_label(&o), "Default model");
    }

    #[test]
    fn snaps_effort_down_and_drops_auto_and_fast() {
        let o = options();
        let mut t = Turn { model: "old".into(), effort: "xhigh".into(), mode: "auto".into(), fast: true, ultracode: true };
        t.fit(&o);
        assert_eq!(t, Turn { model: "old".into(), effort: "high".into(), ..Default::default() });
    }

    #[test]
    fn default_model_offers_every_level_in_order() {
        let o = options();
        assert_eq!(Turn::default().efforts(&o), ["low", "medium", "high", "xhigh", "max"]);
        let mut t = Turn { model: "old".into(), effort: "max".into(), ..Default::default() };
        t.next_effort(&o);
        assert_eq!(t.effort, "");
        t.next_effort(&o);
        assert_eq!(effort_label(&t.effort), "Low");
        assert_eq!(effort_label("xhigh"), "Extra high");
    }

    #[test]
    fn names_modes_the_island_has_not_met() {
        assert_eq!(mode_info("dontAsk").name, "Dont ask");
        assert_eq!(mode_info("full-auto").name, "Full auto");
        assert_eq!(mode_info("autoQA").name, "Auto QA");
        assert_eq!(mode_info("plan").name, "Plan");
        let o = AgentOptions::default();
        assert_eq!(modes("claude", &o).iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Default", "Plan", "Accept edits", "Auto", "Bypass permissions"]);
        assert_eq!(modes("codex", &o).len(), 3);
        assert_eq!(checked(30), "checked just now");
        assert_eq!(checked(240), "checked 4 min ago");
    }

    #[test]
    fn keeps_choices_while_the_list_loads() {
        let mut t = Turn { model: "opus".into(), ..Default::default() };
        t.fit(&AgentOptions::default());
        assert_eq!(t.model, "opus");
    }

    #[test]
    fn settings_carry_only_choices() {
        let o = options();
        assert_eq!(Turn::default().settings(&o), Value::Null);
        let t = Turn { mode: "plan".into(), ..Default::default() };
        assert_eq!(t.settings(&o), json!({"model": null, "effort": null, "mode": "plan", "fast": false, "ultracode": false, "name": null}));
        let t = Turn { model: "opus".into(), effort: "high".into(), fast: true, ..Default::default() };
        assert_eq!(t.settings(&o)["name"], "Opus 5.5");
    }
}
