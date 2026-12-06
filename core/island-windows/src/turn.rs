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
}

/// One agent's menus from `chatOptions`; `loading` while the core is still asking the CLI.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct AgentOptions {
    #[serde(default)]
    pub models: Vec<ModelOption>,
    #[serde(default)]
    pub loading: bool,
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

impl Turn {
    pub fn chosen<'a>(&self, o: &'a AgentOptions) -> Option<&'a ModelOption> {
        o.models.iter().find(|m| m.id == self.model)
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
        };
        AgentOptions { models: vec![m("opus", "Opus 5.5", &["low", "medium", "high", "xhigh", "max"], true, true), m("old", "Opus 4.6", &["low", "medium", "high", "max"], false, false)], loading: false }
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
