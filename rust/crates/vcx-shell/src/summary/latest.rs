//! How a session's last reply ended and when the session last changed hands, for its card.

use serde_json::{Value, json};
use vcx_model::{Object, SessionState, markdown};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Latest {
    /// The band a finished reply ended on: `next`, `waiting` or `done`.
    pub ending: Option<String>,
    /// In epoch seconds: the reply's end, or the prompt a running turn answers.
    pub since: Option<f64>,
    /// The question it ended on, as HTML: for a host window, left out of the card's JSON.
    pub question: Option<String>,
    /// The same question as words to read aloud: for this app alone, left out of the card's JSON.
    pub spoken: Option<String>,
}

impl Latest {
    /// `state`: Fleet's word for the session (`Summary::state`).
    pub fn of(state: &SessionState, fleet_state: &str) -> Option<Self> {
        let asked = state.rows.iter().rposition(|row| row.kind == "user")?;
        let items = |kind: &'static str| state.rows[asked..].iter().filter(move |row| row.kind == kind).flat_map(|row| &row.items).filter_map(|id| state.items.get(id));
        let sent = items("user").filter_map(|item| number(item, "sentAt")).next_back();
        if matches!(fleet_state, "working" | "waiting") {
            return Some(Self { ending: None, since: sent, question: None, spoken: None });
        }
        let text = |item: &Object| item.get("text").and_then(Value::as_str).filter(|text| !text.trim().is_empty()).map(str::to_owned);
        let reply = items("assistant").filter(|item| text(item).is_some()).last();
        let said = reply.and_then(text).unwrap_or_default();
        let ending = markdown::ending(&said).map(str::to_owned);
        let took = reply.and_then(|item| number(item, "turnSeconds")).unwrap_or_default();
        Some(Self { ending, since: sent.map(|sent| sent + took), question: markdown::question(&said), spoken: markdown::spoken_question(&said) })
    }

    pub fn to_json(&self) -> Value {
        json!({"ending": self.ending, "since": self.since})
    }

    pub fn from_json(value: &Value) -> Option<Self> {
        value.is_object().then(|| Self { ending: value["ending"].as_str().map(str::to_owned), since: value["since"].as_f64(), question: None, spoken: None })
    }
}

fn number(item: &Object, key: &str) -> Option<f64> {
    item.get(key).and_then(Value::as_f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn latest(fleet_state: &str) -> Latest {
        let state = json!({"rows": [
            {"id": "R1", "kind": "user", "items": [{"id": "u", "type": "userMessage", "content": [{"type": "text", "text": "Fix it"}], "sentAt": 100.0}]},
            {"id": "R2", "kind": "assistant", "items": [{"id": "a", "type": "agentMessage", "text": "⟶ It works.\n\n⟶ Next: Ship it?\n", "turnSeconds": 20.0}]}
        ]});
        Latest::of(&SessionState::from_snapshot(state.as_object().unwrap()), fleet_state).unwrap()
    }

    #[test]
    fn says_how_a_finished_reply_ended_and_when() {
        let asked = latest("ready");

        assert_eq!((asked.ending.as_deref(), asked.since), (Some("next"), Some(120.0)));
        assert!(asked.question.as_deref().is_some_and(|html| html.contains("Ship it?") && !html.contains("It works")), "{asked:?}");
        assert_eq!(Latest::from_json(&asked.to_json()), Some(Latest { question: None, spoken: None, ..asked }));
    }

    #[test]
    fn dates_a_running_turn_from_its_prompt_without_an_ending() {
        assert_eq!(latest("working"), Latest { ending: None, since: Some(100.0), question: None, spoken: None });
    }
}
