//! What a session's card says under its name: the question or answer its last reply ended on, or what it works on.

use serde_json::{Value, json};
use vcx_model::{Object, SessionState, markdown, requests};

/// More than one line of a card holds.
const MAX_CHARS: usize = 200;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Latest {
    pub text: String,
    /// The band a finished reply ended on: `next`, `waiting` or `done`.
    pub ending: Option<String>,
    /// When it last changed hands, in epoch seconds: the reply's end, or the prompt a running turn answers.
    pub since: Option<f64>,
}

impl Latest {
    /// `state`: Fleet's word for the session (`Summary::state`).
    pub fn of(state: &SessionState, fleet_state: &str) -> Option<Self> {
        let asked = state.rows.iter().rposition(|row| row.kind == "user")?;
        let items = |kind: &'static str| state.rows[asked..].iter().filter(move |row| row.kind == kind).flat_map(|row| &row.items).filter_map(|id| state.items.get(id));
        let sent = items("user").filter_map(|item| number(item, "sentAt")).next_back();
        let reply = items("assistant").filter(|item| text(item).is_some_and(|text| !text.trim().is_empty())).last();
        let said = reply.and_then(text).unwrap_or_default();
        let running = matches!(fleet_state, "working" | "waiting");
        if fleet_state == "waiting" {
            return Some(Self { text: clipped(&asking(state)), ending: None, since: sent });
        }
        let ending = markdown::ending(said).filter(|_| !running);
        let since = if running { sent } else { sent.map(|sent| sent + reply.and_then(|item| number(item, "turnSeconds")).unwrap_or_default()) };
        let (ending, line) = match ending {
            Some((kind, line)) => (Some(kind.to_owned()), line),
            None if said.is_empty() => (None, items("user").filter_map(prompt).map(|prompt| markdown::first_line(&prompt)).find(|line| !line.is_empty()).unwrap_or_default()),
            None => (None, markdown::first_line(said)),
        };
        Some(Self { text: clipped(&line), ending, since })
    }

    pub fn to_json(&self) -> Value {
        json!({"text": self.text, "ending": self.ending, "since": self.since})
    }

    pub fn from_json(value: &Value) -> Option<Self> {
        Some(Self { text: value["text"].as_str()?.to_owned(), ending: value["ending"].as_str().map(str::to_owned), since: value["since"].as_f64() })
    }
}

/// The question or the approval the session waits on.
fn asking(state: &SessionState) -> String {
    let request = requests::views(state.meta.get("permissions")).into_iter().next().unwrap_or_default();
    let words = request["questions"][0]["question"].as_str().or_else(|| request["reason"].as_str());
    markdown::first_line(words.unwrap_or_default())
}

fn text(item: &Object) -> Option<&str> {
    item.get("text").and_then(Value::as_str)
}

fn prompt(item: &Object) -> Option<String> {
    item.get("content")?.as_array()?.iter().find_map(|part| part["text"].as_str()).map(str::to_owned)
}

fn number(item: &Object, key: &str) -> Option<f64> {
    item.get(key).and_then(Value::as_f64)
}

fn clipped(text: &str) -> String {
    text.chars().take(MAX_CHARS).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn latest(fleet_state: &str, reply: &str, meta: Value) -> Latest {
        let mut state = json!({"rows": [
            {"id": "R1", "kind": "user", "items": [{"id": "u", "type": "userMessage", "content": [{"type": "text", "text": "Fix the **bar**\nplease"}], "sentAt": 100.0}]},
            {"id": "R2", "kind": "assistant", "items": [{"id": "a", "type": "agentMessage", "text": reply, "turnSeconds": 20.0}]}
        ]});
        state.as_object_mut().unwrap().extend(meta.as_object().unwrap().clone());
        Latest::of(&SessionState::from_snapshot(state.as_object().unwrap()), fleet_state).unwrap()
    }

    #[test]
    fn says_the_question_a_finished_reply_ended_on_and_when() {
        let asked = latest("ready", "⟶ It works.\n\n- one\n\n⟶ Next: Ship `main` to [the site](https://a.b)?", json!({}));

        assert_eq!(asked, Latest { text: "Ship main to the site?".into(), ending: Some("next".into()), since: Some(120.0) });
        assert_eq!(Latest::from_json(&asked.to_json()), Some(asked));
    }

    #[test]
    fn says_what_a_running_turn_works_on_since_its_prompt() {
        let told = latest("working", "Found the cause.", json!({}));
        let silent = latest("working", "", json!({}));

        assert_eq!((told.text.as_str(), told.ending, told.since), ("Found the cause.", None, Some(100.0)));
        assert_eq!(silent.text, "Fix the bar");
    }

    #[test]
    fn says_the_approval_a_session_waits_on() {
        let permissions = json!({"permissions": [{"id": "P", "rpcID": 1, "method": "item/commandExecution/requestApproval", "params": {"command": "ls", "reason": "List the folder"}}]});

        assert_eq!(latest("waiting", "Looking.", permissions).text, "List the folder");
    }
}
