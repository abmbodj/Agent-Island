//! What the panel shows about sessions, decided without Win32: the snapshot and chat list as the core
//! sends them, and the words for states, times and usage. Ported from the macOS app's RowParts and Fmt so
//! both apps say the same thing, and tested on every system.
use serde::Deserialize;
use serde_json::Value;

pub type Millis = i64;

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug, Hash, Default)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Working,
    #[default]
    Idle,
    NeedsInput,
    Finished,
    Ended,
    Error,
    Stale,
}

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Snapshot {
    pub sessions: Vec<Session>,
    pub attention: usize,
    pub usage: Usage,
    pub paused: bool,
}

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Session {
    pub id: String,
    pub agent: String,
    pub cwd: String,
    pub project: String,
    pub project_root: Option<String>,
    pub state: State,
    pub activity: String,
    pub since: Millis,
    pub pending: Vec<Attention>,
    pub plans: Vec<ObservedPlan>,
    pub subagents: Vec<Subagent>,
    pub pid: Option<i32>,
    pub terminal: Terminal,
    pub inline: bool,
    pub pr_offer: Option<String>,
    pub transcript_path: Option<String>,
    pub codex_home: Option<String>,
}

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Attention {
    pub id: u64,
    pub tool: String,
    pub since: Millis,
    pub kind: String,
    pub title: String,
    pub detail: String,
    pub diff: Option<Diff>,
    pub questions: Vec<Question>,
    pub can_allow_session: bool,
    pub held: bool,
    pub subagent: Option<String>,
    pub note: Option<String>,
    pub releasable: bool,
}

impl Attention {
    pub fn is_plan(&self) -> bool {
        self.kind == "plan" || self.tool == "ExitPlanMode"
    }
}

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Diff {
    pub added: usize,
    pub removed: usize,
    pub text: String,
}

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Question {
    pub id: String,
    pub question: String,
    pub header: String,
    pub options: Vec<Choice>,
    pub multi_select: bool,
    pub allows_other: bool,
    pub secret: bool,
}

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Choice {
    pub label: String,
    pub description: String,
}

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ObservedPlan {
    pub version: u64,
    pub markdown: String,
    pub status: String,
}

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Subagent {
    pub id: String,
    pub kind: String,
    pub activity: String,
    pub done: bool,
    pub since: Millis,
}

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Terminal {
    pub program: Option<String>,
    pub host_session: Option<String>,
    pub pids: Vec<i32>,
}

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Usage {
    pub claude: Option<AgentUsage>,
    pub codex: Option<AgentUsage>,
}

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentUsage {
    pub observed_at: Millis,
    pub windows: Vec<LimitWindow>,
    pub credits: Option<Credits>,
}

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct LimitWindow {
    pub label: String,
    pub used_percent: f64,
    pub resets_at: Millis,
}

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Credits {
    pub observed_at: Millis,
    pub used: f64,
    pub limit: Option<f64>,
    pub currency: String,
}

/// A chat made in the island, from `chatList`.
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Chat {
    pub id: u64,
    pub agent: String,
    pub cwd: String,
    pub title: String,
    pub status: String,
    pub session_id: Option<String>,
    pub error: Option<String>,
    pub needs_input: bool,
    pub handoff: Option<Value>,
    pub handoff_error: Option<String>,
}

impl Chat {
    pub fn state(&self) -> State {
        match self.status.as_str() {
            _ if self.needs_input => State::NeedsInput,
            "running" => State::Working,
            "failed" => State::Error,
            _ => State::Idle,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct Key {
    pub agent: String,
    pub id: String,
}

impl Key {
    pub fn new(agent: &str, id: &str) -> Key {
        Key { agent: agent.into(), id: id.into() }
    }

    /// "agent:id", the form saved titles and archives are stored under (as on macOS).
    pub fn stored(&self) -> String {
        format!("{}:{}", self.agent, self.id)
    }

    pub fn parse(stored: &str) -> Option<Key> {
        stored.split_once(':').map(|(a, i)| Key::new(a, i))
    }
}

impl Snapshot {
    pub fn session(&self, key: &Key) -> Option<&Session> {
        self.sessions.iter().find(|s| s.agent == key.agent && s.id == key.id)
    }

    /// Requests waiting on the user, including questions an island chat asks inline.
    pub fn needs_you(&self) -> usize {
        self.attention + self.sessions.iter().filter(|s| s.state == State::NeedsInput && s.pending.is_empty()).count()
    }

    /// Every held card, oldest first, with the session it belongs to.
    pub fn cards(&self) -> Vec<(&Session, &Attention)> {
        let mut out: Vec<_> = self.sessions.iter().flat_map(|s| s.pending.iter().map(move |a| (s, a))).collect();
        out.sort_by_key(|(_, a)| a.since);
        out
    }
}

/// What the tray icon and its tooltip say, worded like the macOS island's VoiceOver label.
pub fn summary(snapshot: &Snapshot) -> String {
    if snapshot.paused {
        return "Agent Island: monitoring paused".into();
    }
    let n = snapshot.sessions.len();
    if n == 0 {
        return "Agent Island: no agent sessions".into();
    }
    let count = |s: State| snapshot.sessions.iter().filter(|x| x.state == s).count();
    let mut parts = vec![format!("{n} agent session{}", if n == 1 { "" } else { "s" })];
    let working = count(State::Working);
    let finished = count(State::Finished);
    if working > 0 { parts.push(format!("{working} working")) }
    if finished > 0 { parts.push(format!("{finished} finished")) }
    let needs = snapshot.needs_you();
    if needs > 0 { parts.push(format!("{needs} need{} your input", if needs == 1 { "s" } else { "" })) }
    parts.join(", ")
}

/// The strongest thing in the tray: it picks the icon's mark.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Light {
    Off,
    Quiet,
    Working,
    Done,
    NeedsYou,
}

pub fn light(snapshot: &Snapshot) -> Light {
    let has = |s: State| snapshot.sessions.iter().any(|x| x.state == s);
    if snapshot.paused || snapshot.sessions.is_empty() {
        Light::Off
    } else if snapshot.needs_you() > 0 {
        Light::NeedsYou
    } else if has(State::Finished) {
        Light::Done
    } else if has(State::Working) {
        Light::Working
    } else {
        Light::Quiet
    }
}

/// Mote's mood, strongest first; it only ever shows what the core reported.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mood {
    Asking,
    Concerned,
    Composing,
    Working,
    Resting,
}

pub fn mood(snapshot: &Snapshot, composing: bool) -> Mood {
    let has = |s: State| snapshot.sessions.iter().any(|x| x.state == s);
    if snapshot.needs_you() > 0 {
        Mood::Asking
    } else if has(State::Error) {
        Mood::Concerned
    } else if composing {
        Mood::Composing
    } else if has(State::Working) {
        Mood::Working
    } else {
        Mood::Resting
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    Active,
    Attention,
    Done,
    Quiet,
}

/// A row's state label: always a word and a glyph, so state never rests on color alone.
pub fn status(state: State, pending: &[Attention]) -> (&'static str, Tone) {
    match state {
        State::Working => ("Working", Tone::Active),
        State::NeedsInput => match pending.first() {
            Some(a) if a.is_plan() => ("Plan ready", Tone::Attention),
            Some(a) if a.kind == "question" => ("Question", Tone::Attention),
            Some(a) if a.kind == "approval" => ("Needs approval", Tone::Attention),
            _ => ("Needs you", Tone::Attention),
        },
        State::Finished => ("Done", Tone::Done),
        State::Idle => ("Idle", Tone::Quiet),
        State::Ended => ("Ended", Tone::Quiet),
        State::Error => ("Failed", Tone::Quiet),
        State::Stale => ("Stale", Tone::Quiet),
    }
}

/// A row's second line: what the agent is doing, or why it waits.
pub fn detail(state: State, s: Option<&Session>) -> Option<String> {
    let activity = s.map(|s| s.activity.clone()).filter(|a| !a.is_empty());
    match state {
        State::Working => activity,
        State::NeedsInput => s.and_then(|s| s.pending.first()).map(|a| if a.title.is_empty() { a.tool.clone() } else { a.title.clone() }).or(activity),
        State::Error => Some("Exited unexpectedly".into()),
        State::Stale => Some("No activity for 30m".into()),
        _ => None,
    }
}

/// "12s", "4m", "2h 05m", "3d": whole minutes past a minute, so the eye doesn't see a ticking clock.
pub fn elapsed(since: Millis, now: Millis) -> String {
    let s = ((now - since) / 1000).max(0);
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m", s / 60),
        3600..86400 => format!("{}h {:02}m", s / 3600, s % 3600 / 60),
        _ => format!("{}d", s / 86400),
    }
}

/// Time until a reset: "12m", "3h 4m", "2d 5h".
pub fn until(at: Millis, now: Millis) -> String {
    let s = ((at - now) / 1000).max(0);
    match s {
        0..3600 => format!("{}m", (s / 60).max(1)),
        3600..86400 => format!("{}h {}m", s / 3600, s % 3600 / 60),
        _ => format!("{}d {}h", s / 86400, s % 86400 / 3600),
    }
}

/// "$4.20 of $50 this month", from minor units (cents).
pub fn credits(c: &Credits) -> String {
    let money = |minor: f64| {
        let value = minor / 100.0;
        let amount = if value == value.round() { format!("{value:.0}") } else { format!("{value:.2}") };
        if c.currency.eq_ignore_ascii_case("USD") { format!("${amount}") } else { format!("{amount} {}", c.currency) }
    };
    match c.limit {
        Some(limit) => format!("{} of {} this month", money(c.used), money(limit)),
        None => format!("{} this month", money(c.used)),
    }
}

/// A usage window's name: "5h" → "5-hour", "7d"/"wk" → "Weekly".
pub fn window_label(label: &str) -> String {
    match label {
        "5h" => "5-hour".into(),
        "7d" | "wk" | "week" | "weekly" => "Weekly".into(),
        other => other.into(),
    }
}

/// A folder as a person writes it: `~\dev\project`.
pub fn tilde(cwd: &str, home: &str) -> String {
    if home.is_empty() {
        return cwd.into();
    }
    // Compared without regard to case, as Windows does, but cut by the original's own byte length.
    let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    if same(cwd, home) {
        return "~".into();
    }
    for sep in ['\\', '/'] {
        let prefix = format!("{home}{sep}");
        if let Some(head) = cwd.get(..prefix.len())
            && same(head, &prefix)
        {
            return format!("~{sep}{}", &cwd[prefix.len()..]);
        }
    }
    cwd.into()
}

fn is_absolute(path: &str) -> bool {
    let b = path.as_bytes();
    path.starts_with('/') || path.starts_with("\\\\") || (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
}

/// A project folder, normalized without touching the disk: separators collapsed, no trailing one.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Project {
    pub id: String,
    pub hint: Option<String>,
}

impl Project {
    pub fn new(path: &str) -> Project {
        if !is_absolute(path) {
            return Project::default();
        }
        let sep = if path.starts_with('/') { '/' } else { '\\' };
        let unc = path.starts_with("\\\\");
        let parts: Vec<&str> = path.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
        let joined = parts.join(&sep.to_string());
        let id = match (sep, unc) {
            ('/', _) => format!("/{joined}"),
            (_, true) => format!("\\\\{joined}"),
            _ if parts.len() == 1 => format!("{joined}\\"),
            _ => joined,
        };
        Project { id, hint: None }
    }

    pub fn name(&self) -> String {
        if self.id.is_empty() {
            return "No project".into();
        }
        self.id.split(['/', '\\']).rfind(|p| !p.is_empty()).map(str::to_string).unwrap_or_else(|| self.id.clone())
    }
}

/// Collapse whitespace and cap a user-given title at 120 characters, as on macOS.
pub fn clean_title(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(agent: &str, id: &str, state: State, cwd: &str) -> Session {
        Session { agent: agent.into(), id: id.into(), state, cwd: cwd.into(), project: Project::new(cwd).name(), ..Default::default() }
    }

    #[test]
    fn tilde_ignores_case_and_never_cuts_inside_a_character() {
        assert_eq!(tilde(r"c:\users\ann\dev", r"C:\Users\Ann"), r"~\dev");
        assert_eq!(tilde(r"C:\İİ\x", r"C:\ii"), r"C:\İİ\x");
        assert_eq!(tilde(r"C:\Users\Ann", r"C:\users\ann"), "~");
    }

    #[test]
    fn the_snapshot_parses_as_the_core_sends_it() {
        let json = r#"{"sessions":[{"id":"a","agent":"claude","cwd":"C:\\dev\\app","project":"app","state":"needsInput",
            "activity":"","since":5,"pending":[{"id":7,"tool":"Bash","since":5,"kind":"approval","title":"Run command",
            "detail":"ls","diff":null,"questions":[],"canAllowSession":true,"held":true,"subagent":null,"note":null,
            "releasable":false}],"plans":[],"subagents":[],"pid":12,"terminal":{"program":null,"pids":[1,2]},
            "lastEvent":5,"inline":false,"prOffer":null,"transcriptPath":null}],"attention":1,
            "usage":{"claude":{"observedAt":1,"windows":[{"label":"5h","usedPercent":12.0,"resetsAt":9}]}},"paused":false}"#;
        let s: Snapshot = serde_json::from_str(json).unwrap();
        assert_eq!(s.sessions[0].state, State::NeedsInput);
        assert!(s.sessions[0].pending[0].can_allow_session);
        assert_eq!(s.usage.claude.unwrap().windows[0].used_percent, 12.0);
        assert_eq!(status(State::NeedsInput, &s.sessions[0].pending).0, "Needs approval");
    }

    #[test]
    fn the_summary_reads_like_the_macos_label() {
        let mut s = Snapshot::default();
        assert_eq!(summary(&s), "Agent Island: no agent sessions");
        s.sessions = vec![session("claude", "1", State::Working, "/a"), session("codex", "2", State::Finished, "/b"), session("claude", "3", State::NeedsInput, "/c")];
        assert_eq!(summary(&s), "3 agent sessions, 1 working, 1 finished, 1 needs your input");
        assert_eq!(light(&s), Light::NeedsYou);
        assert_eq!(mood(&s, false), Mood::Asking);
    }

    #[test]
    fn times_read_at_a_glance() {
        assert_eq!(elapsed(0, 12_000), "12s");
        assert_eq!(elapsed(0, 240_000), "4m");
        assert_eq!(elapsed(0, 7_500_000), "2h 05m");
        assert_eq!(elapsed(0, 3 * 86_400_000), "3d");
        assert_eq!(until(60_000 * 30, 0), "30m");
        assert_eq!(until(0, 5), "1m");
    }

    #[test]
    fn credits_and_windows_are_worded() {
        let c = Credits { used: 420.0, limit: Some(5000.0), currency: "USD".into(), observed_at: 0 };
        assert_eq!(credits(&c), "$4.20 of $50 this month");
        assert_eq!(window_label("5h"), "5-hour");
        assert_eq!(window_label("7d"), "Weekly");
    }

    #[test]
    fn windows_and_unix_folders_normalize() {
        assert_eq!(Project::new("C:\\dev\\\\app\\").id, "C:\\dev\\app");
        assert_eq!(Project::new("C:/dev/app").name(), "app");
        assert_eq!(Project::new("C:\\").name(), "C:");
        assert_eq!(Project::new("/Users/x//app/").id, "/Users/x/app");
        assert_eq!(Project::new("relative").name(), "No project");
        assert_eq!(tilde("C:\\Users\\ab\\dev", "C:\\Users\\ab"), "~\\dev");
        assert_eq!(tilde("c:\\users\\ab", "C:\\Users\\ab"), "~");
    }

    #[test]
    fn stored_keys_round_trip() {
        let k = Key::new("codex", "019a:b");
        assert_eq!(Key::parse(&k.stored()), Some(k));
        assert_eq!(clean_title("  a \n b  "), "a b");
    }
}
