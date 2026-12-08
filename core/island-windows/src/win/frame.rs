//! A screen's layout as data: the controls it places, the text and fills the panel paints, and where its
//! text fields go. Screens build a `Frame`; the panel turns it into windows and paint.
use super::util::{self, Font, Fonts, color, px};
use crate::entries::EntryId;
use crate::lines::Route;
use crate::model::{Key, Tone};
use windows_sys::Win32::Foundation::{COLORREF, HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::*;

/// What a control does when used.
#[derive(Clone, PartialEq, Debug)]
pub enum Act {
    Route(Route),
    Back,
    Search,
    NewChat,
    Page(isize),
    Open(EntryId),
    Subagents(Key),
    Project(String),
    Allow(u64),
    Deny(u64),
    AllowSession(u64),
    Pick(u64, usize),
    SubmitPicks(u64),
    SubmitText(u64),
    Undo,
    Card(isize),
    AnswerIn(Key),
    ReadPlan(u64),
    /// Show or fold away the usage meters.
    Usage,
    Custom(u32),
}

/// How a control is drawn.
#[derive(Clone, PartialEq, Debug)]
pub enum Look {
    /// A label in `color` on an optional fill, centered unless `left`.
    Plain { label: String, font: Font, color: COLORREF, fill: Option<COLORREF>, left: bool },
    /// A glyph from Segoe MDL2 Assets.
    Icon(char),
    /// A quiet disclosure: a small glyph then a label in `secondary`, as macOS's Usage toggle.
    Toggle { glyph: char, label: String, shut: bool },
    Row(RowLook),
    /// A quiet picker chip (`PickerChip`): name, a detail in `secondary`, a chevron; lifted when `on`, and
    /// tinted (Ultracode's violet) when `tint` is set.
    Chip { icon: Option<char>, label: String, detail: Option<String>, chevron: bool, on: bool, tint: Option<COLORREF> },
    /// A picker tray's row (`TrayRow`): an optional glyph, the name, a detail in `secondary`, a check
    /// when `selected`. `hint` is drawn lifted, as the keyboard's place in the command tray.
    TrayRow { icon: Option<char>, name: String, detail: String, selected: bool, hint: bool },
    /// A tray row with a switch at its end (`SwitchRow`): Fast mode, Ultracode.
    Switch { icon: char, name: String, detail: String, on: bool },
    /// One level of a segmented row (`EffortSegments`), lifted when chosen.
    Pill { label: String, on: bool },
    /// A 24 pt glyph button, round on `fill` when set (the send button).
    Glyph { glyph: char, fill: Option<COLORREF>, ink: COLORREF },
    /// One side of the agent toggle: the mark and the name, on a capsule when chosen.
    Segment { agent: String, label: String, on: bool },
}

#[derive(Clone, PartialEq, Debug)]
pub enum Kind {
    Text { s: String, font: Font, color: COLORREF, flags: u32 },
    Fill { color: COLORREF, radius: i32 },
    /// An agent's official mark, with its state glyph as a corner badge when `badge` is set.
    Mark { agent: String, badge: Option<crate::model::State> },
    Button { look: Look, act: Act, name: String },
}

#[derive(Clone)]
pub struct Item {
    pub r: RECT,
    pub kind: Kind,
}

/// The persistent text fields a screen may place.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Field {
    Search,
    Answer,
    /// The answer to a secret question: typed characters show as dots.
    Secret,
    Composer,
    Transcript,
}
pub const FIELDS: [Field; 5] = [Field::Search, Field::Answer, Field::Secret, Field::Composer, Field::Transcript];

/// A screen's layout: items, where its fields go, and its height in pixels.
pub struct Frame<'a> {
    pub hwnd: HWND,
    pub dc: HDC,
    pub fonts: &'a mut Fonts,
    pub width: i32,
    pub items: Vec<Item>,
    pub fields: Vec<(Field, RECT)>,
    pub y: i32,
    pub limit: i32,
}

impl Frame<'_> {
    pub fn px(&self, dip: f32) -> i32 {
        px(self.hwnd, dip)
    }

    pub fn font(&mut self, f: Font) -> HFONT {
        self.fonts.get(self.hwnd, f)
    }

    pub fn measure(&mut self, s: &str, f: Font) -> i32 {
        let font = self.font(f);
        util::measure(self.dc, s, font)
    }

    pub fn text(&mut self, r: RECT, s: impl Into<String>, font: Font, color: COLORREF, flags: u32) {
        self.items.push(Item { r, kind: Kind::Text { s: s.into(), font, color, flags } });
    }

    pub fn fill(&mut self, r: RECT, color: COLORREF, radius: f32) {
        let radius = self.px(radius);
        self.items.push(Item { r, kind: Kind::Fill { color, radius } });
    }

    pub fn mark(&mut self, r: RECT, agent: &str, badge: Option<crate::model::State>) {
        self.items.push(Item { r, kind: Kind::Mark { agent: agent.into(), badge } });
    }

    pub fn button(&mut self, r: RECT, look: Look, act: Act, name: impl Into<String>) {
        self.items.push(Item { r, kind: Kind::Button { look, act, name: name.into() } });
    }

    /// A text button sized to its label.
    pub fn chip(&mut self, x: i32, y: i32, h: i32, label: &str, act: Act, primary: bool) -> i32 {
        let w = self.measure(label, Font::Strong) + self.px(20.0);
        let r = RECT { left: x, top: y, right: x + w, bottom: y + h };
        let (fill, ink) = if primary { (color::INK, color::PANEL) } else { (color::LIFT_BLOCK, color::INK) };
        self.button(r, Look::Plain { label: label.into(), font: Font::Strong, color: ink, fill: Some(fill), left: false }, act, label);
        w
    }

    /// The height of one line of `font`, as `para` draws it.
    pub fn line(&mut self, font: Font) -> i32 {
        let f = self.font(font);
        util::measure_wrapped(self.dc, "Ag", f, 10_000).max(1)
    }

    /// A wrapped paragraph at the current y, capped at `max_lines`; advances y past it.
    pub fn para(&mut self, left: i32, right: i32, s: &str, font: Font, color: COLORREF, max_lines: usize) {
        if s.is_empty() {
            return;
        }
        let f = self.font(font);
        let full = util::measure_wrapped(self.dc, s, f, right - left);
        let line = util::measure_wrapped(self.dc, "Ag", f, 10_000).max(1);
        let h = full.min(line * max_lines as i32);
        let flags = DT_WORDBREAK | DT_EDITCONTROL | if full > h { DT_END_ELLIPSIS } else { 0 };
        self.text(RECT { left, top: self.y, right, bottom: self.y + h }, s, font, color, flags);
        self.y += h;
    }

    pub fn field(&mut self, f: Field, r: RECT) {
        self.fields.push((f, r));
    }

    pub fn row(&self, top: i32, h: f32) -> RECT {
        RECT { left: self.px(8.0), top, right: self.width - self.px(8.0), bottom: top + self.px(h) }
    }
}

/// What a session row shows; drawn by the panel when Windows asks the row's button to paint.
#[derive(Clone, PartialEq, Debug)]
pub struct RowLook {
    pub agent: String,
    pub title: String,
    pub context: Option<String>,
    pub status: &'static str,
    pub state: crate::model::State,
    pub tone: Tone,
    pub elapsed: String,
    pub detail: Option<String>,
    pub selected: bool,
}
