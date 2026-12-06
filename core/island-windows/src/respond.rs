//! Answering held requests, ported from the macOS panel: a response waits out a 2 s undo window before it
//! goes to the core, then a receipt shows for 1.2 s. Multi-question cards collect each answer first.
//! Time is passed in, so the whole flow is tested without a clock or a window.
use crate::model::{Attention, Millis, Question};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

pub const UNDO_MS: Millis = 2000;
pub const RECEIPT_MS: Millis = 1200;

#[derive(Clone, Debug, PartialEq)]
pub struct Staged {
    pub id: u64,
    /// Which control was used, so its ring shows the undo countdown.
    pub button: String,
    pub decision: Option<String>,
    pub answers: Option<BTreeMap<String, String>>,
    pub receipt: &'static str,
    pub started: Millis,
}

#[derive(Default, Debug)]
pub struct Responder {
    pub staged: Option<Staged>,
    pub receipt: Option<(&'static str, Millis)>,
    pub free_text: String,
    pub card_index: usize,
    answered: HashMap<u64, BTreeMap<String, String>>,
    picks: HashMap<u64, HashSet<String>>,
}

impl Responder {
    pub fn allow(&mut self, a: &Attention, now: Millis) {
        self.stage(a, "allow", Some("allow"), None, "Approved", now);
    }

    pub fn deny(&mut self, a: &Attention, now: Millis) {
        self.stage(a, "deny", Some("deny"), None, "Denied", now);
    }

    pub fn allow_session(&mut self, a: &Attention, now: Millis) {
        if a.can_allow_session {
            self.stage(a, "session", Some("allowSession"), None, "Allowed for this session", now);
        }
    }

    /// Step between cards; not while an answer waits out its undo window.
    pub fn step(&mut self, delta: isize, count: usize) {
        if count > 1 && self.staged.is_none() {
            let i = self.card_index.min(count - 1) as isize;
            self.card_index = (i + delta).rem_euclid(count as isize) as usize;
            self.free_text.clear();
        }
    }

    /// The question still to be answered on a (possibly multi-question) card.
    pub fn question<'a>(&self, a: &'a Attention) -> Option<&'a Question> {
        let done = self.answered.get(&a.id);
        a.questions.iter().find(|q| done.is_none_or(|d| !d.contains_key(&q.question)))
    }

    pub fn picked(&self, a: &Attention, label: &str) -> bool {
        self.picks.get(&a.id).is_some_and(|p| p.contains(label))
    }

    /// Choose option `n` of the current question: toggles it on a multi-select, answers it otherwise.
    pub fn pick(&mut self, a: &Attention, n: usize, now: Millis) {
        let Some(q) = self.question(a).cloned() else { return };
        if n >= q.options.len() || self.staged.is_some() {
            return;
        }
        let label = q.options[n].label.clone();
        if q.multi_select {
            let p = self.picks.entry(a.id).or_default();
            if !p.remove(&label) {
                p.insert(label);
            }
        } else {
            self.record(a, &q, label, format!("option{n}"), now);
        }
    }

    pub fn submit_picks(&mut self, a: &Attention, now: Millis) {
        let Some(q) = self.question(a).cloned() else { return };
        let Some(p) = self.picks.get(&a.id).filter(|p| !p.is_empty()) else { return };
        if self.staged.is_some() {
            return;
        }
        let value = q.options.iter().map(|o| o.label.as_str()).filter(|l| p.contains(*l)).collect::<Vec<_>>().join(", ");
        self.record(a, &q, value, "submit".into(), now);
    }

    /// While an answer waits out its undo window, the field keeps its text rather than dropping it.
    pub fn submit_text(&mut self, a: &Attention, now: Millis) {
        let text = self.free_text.trim().to_string();
        let Some(q) = self.question(a).cloned() else { return };
        if self.staged.is_none() && !text.is_empty() {
            self.record(a, &q, text, "other".into(), now);
        }
    }

    /// Undoing a typed answer gives the text back to the field.
    pub fn undo(&mut self, cards: &[&Attention]) {
        if let Some(s) = self.staged.take() {
            if s.button == "other" {
                if let Some(a) = cards.iter().find(|a| a.id == s.id) {
                    if let (Some(q), Some(answers)) = (self.question(a), &s.answers) {
                        if let Some(text) = answers.get(&q.question) {
                            self.free_text = text.clone();
                        }
                    }
                }
            }
        }
    }

    /// Advance the clock: returns the `answer` command once a staged response's undo window closes.
    pub fn tick(&mut self, now: Millis) -> Option<Value> {
        if self.receipt.is_some_and(|(_, at)| now - at >= RECEIPT_MS) {
            self.receipt = None;
        }
        let s = self.staged.as_ref().filter(|s| now - s.started >= UNDO_MS)?.clone();
        self.staged = None;
        let mut cmd = Map::new();
        cmd.insert("type".into(), json!("answer"));
        cmd.insert("id".into(), json!(s.id));
        if let Some(d) = &s.decision {
            cmd.insert("decision".into(), json!(d));
        }
        if let Some(a) = &s.answers {
            cmd.insert("answers".into(), json!(a));
        }
        self.answered.remove(&s.id);
        self.picks.remove(&s.id);
        self.free_text.clear();
        self.receipt = Some((s.receipt, now));
        Some(Value::Object(cmd))
    }

    /// Fraction of the undo window left, for the countdown ring.
    pub fn remaining(&self, now: Millis) -> f32 {
        self.staged.as_ref().map_or(0.0, |s| (1.0 - (now - s.started) as f32 / UNDO_MS as f32).clamp(0.0, 1.0))
    }

    fn stage(&mut self, a: &Attention, button: &str, decision: Option<&str>, answers: Option<BTreeMap<String, String>>, receipt: &'static str, now: Millis) {
        if self.staged.is_none() {
            self.staged = Some(Staged { id: a.id, button: button.into(), decision: decision.map(Into::into), answers, receipt, started: now });
        }
    }

    fn record(&mut self, a: &Attention, q: &Question, value: String, button: String, now: Millis) {
        let mut done = self.answered.get(&a.id).cloned().unwrap_or_default();
        done.insert(q.question.clone(), value);
        self.free_text.clear();
        // Picks belong to the question just answered; the next one starts with none.
        self.picks.remove(&a.id);
        if a.questions.iter().all(|q| done.contains_key(&q.question)) {
            // The last answer stays out of `answered` until the window closes, so Undo brings back a card
            // you can answer again.
            self.stage(a, &button, None, Some(done), "Answered", now);
        } else {
            self.answered.insert(a.id, done);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Choice;

    fn approval() -> Attention {
        Attention { id: 7, kind: "approval".into(), can_allow_session: true, ..Default::default() }
    }

    fn questions(multi: bool) -> Attention {
        let q = |text: &str| Question {
            question: text.into(),
            options: vec![Choice { label: "A".into(), ..Default::default() }, Choice { label: "B".into(), ..Default::default() }],
            multi_select: multi,
            ..Default::default()
        };
        Attention { id: 9, kind: "question".into(), questions: vec![q("one?"), q("two?")], ..Default::default() }
    }

    #[test]
    fn an_answer_is_sent_only_after_the_undo_window() {
        let mut r = Responder::default();
        r.allow(&approval(), 0);
        r.deny(&approval(), 10);
        assert_eq!(r.tick(1999), None);
        assert_eq!(r.tick(2000), Some(json!({"type": "answer", "id": 7, "decision": "allow"})));
        assert_eq!(r.receipt.map(|r| r.0), Some("Approved"));
        r.tick(3199);
        assert!(r.receipt.is_some());
        r.tick(3200);
        assert!(r.receipt.is_none());
    }

    #[test]
    fn undo_cancels_and_returns_typed_text() {
        let mut r = Responder::default();
        let a = approval();
        r.allow_session(&a, 0);
        r.undo(&[&a]);
        assert_eq!(r.tick(5000), None);

        let mut a = questions(false);
        a.questions.truncate(1);
        r.free_text = "  mine ".into();
        r.submit_text(&a, 0);
        assert!(r.free_text.is_empty());
        r.undo(&[&a]);
        assert_eq!(r.free_text, "mine");
    }

    #[test]
    fn every_question_is_answered_before_the_card_is_sent() {
        let mut r = Responder::default();
        let a = questions(false);
        r.pick(&a, 1, 0);
        assert_eq!(r.question(&a).unwrap().question, "two?");
        assert!(r.staged.is_none());
        r.pick(&a, 0, 0);
        assert_eq!(r.tick(2000), Some(json!({"type": "answer", "id": 9, "answers": {"one?": "B", "two?": "A"}})));
    }

    #[test]
    fn multi_select_toggles_then_submits_in_option_order() {
        let mut r = Responder::default();
        let mut a = questions(true);
        a.questions.truncate(1);
        r.pick(&a, 1, 0);
        r.pick(&a, 0, 0);
        r.pick(&a, 0, 0);
        r.pick(&a, 0, 0);
        assert!(r.picked(&a, "A") && r.picked(&a, "B"));
        r.submit_picks(&a, 0);
        assert_eq!(r.tick(2000).unwrap()["answers"]["one?"], "A, B");
    }

    #[test]
    fn the_next_question_starts_with_no_picks() {
        let mut r = Responder::default();
        let a = questions(true);
        r.pick(&a, 0, 0);
        r.submit_picks(&a, 0);
        assert_eq!(r.question(&a).unwrap().question, "two?");
        assert!(!r.picked(&a, "A"));
    }

    #[test]
    fn stepping_wraps_and_is_blocked_while_staged() {
        let mut r = Responder::default();
        r.step(-1, 3);
        assert_eq!(r.card_index, 2);
        r.allow(&approval(), 0);
        r.step(1, 3);
        assert_eq!(r.card_index, 2);
    }
}
