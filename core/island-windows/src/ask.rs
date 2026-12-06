//! An island chat's question card (the agent's AskUserQuestion): one single-choice question answers on
//! click; anything more collects picks per question and asks for Submit. Mirrors macOS `QuestionCard`.
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Picked option indexes, per question index.
pub type Picks = BTreeMap<usize, Vec<usize>>;

fn questions(set: &Value) -> &[Value] {
    set["questions"].as_array().map_or(&[], Vec::as_slice)
}

fn multi(q: &Value) -> bool {
    q["multiSelect"] == true
}

/// One question that takes one option: a click answers it.
pub fn immediate(set: &Value) -> bool {
    let qs = questions(set);
    qs.len() == 1 && !multi(&qs[0])
}

/// A click on option `o` of question `q`: the answer, when that click answers; otherwise the picks change.
pub fn pick(set: &Value, picks: &mut Picks, q: usize, o: usize) -> Option<Value> {
    let question = questions(set).get(q)?;
    let label = question["options"].get(o)?["label"].as_str()?;
    if immediate(set) {
        let mut out = Map::new();
        out.insert(question["question"].as_str()?.to_string(), Value::from(label));
        return Some(Value::Object(out));
    }
    let chosen = picks.entry(q).or_default();
    if multi(question) {
        match chosen.iter().position(|x| *x == o) {
            Some(i) => {
                chosen.remove(i);
            }
            None => chosen.push(o),
        }
    } else {
        *chosen = vec![o];
    }
    None
}

/// Every question has a pick.
pub fn ready(set: &Value, picks: &Picks) -> bool {
    (0..questions(set).len()).all(|q| picks.get(&q).is_some_and(|p| !p.is_empty()))
}

/// The answers to send: each question's picked labels in the order they were offered.
pub fn answers(set: &Value, picks: &Picks) -> Value {
    let mut out = Map::new();
    for (i, q) in questions(set).iter().enumerate() {
        let chosen = picks.get(&i).cloned().unwrap_or_default();
        let labels: Vec<&str> = q["options"].as_array().into_iter().flatten().enumerate().filter(|(n, _)| chosen.contains(n)).filter_map(|(_, o)| o["label"].as_str()).collect();
        out.insert(q["question"].as_str().unwrap_or_default().to_string(), Value::from(labels.join(", ")));
    }
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn two() -> Value {
        json!({"questions": [
            {"question": "Which?", "options": [{"label": "A"}, {"label": "B"}]},
            {"question": "Extras?", "multiSelect": true, "options": [{"label": "X"}, {"label": "Y"}, {"label": "Z"}]}
        ]})
    }

    #[test]
    fn one_single_choice_question_answers_on_click() {
        let set = json!({"questions": [{"question": "Go?", "options": [{"label": "Yes"}, {"label": "No"}]}]});
        assert!(immediate(&set));
        assert_eq!(pick(&set, &mut Picks::new(), 0, 1), Some(json!({"Go?": "No"})));
    }

    #[test]
    fn more_questions_collect_picks_until_submit() {
        let set = two();
        let mut p = Picks::new();
        assert_eq!(pick(&set, &mut p, 0, 0), None);
        assert!(!ready(&set, &p));
        pick(&set, &mut p, 0, 1);
        pick(&set, &mut p, 1, 2);
        pick(&set, &mut p, 1, 0);
        pick(&set, &mut p, 1, 1);
        pick(&set, &mut p, 1, 1);
        assert!(ready(&set, &p));
        assert_eq!(answers(&set, &p), json!({"Which?": "B", "Extras?": "X, Z"}));
    }

    #[test]
    fn unpicking_the_last_option_is_not_ready() {
        let set = two();
        let mut p = Picks::new();
        pick(&set, &mut p, 0, 0);
        pick(&set, &mut p, 1, 0);
        pick(&set, &mut p, 1, 0);
        assert!(!ready(&set, &p));
    }
}
