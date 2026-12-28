//! The note that asks every agent to say a request back in its own words before acting on it when it may have misread
//! it. Marius confirms the restatement, so a request with several readings never runs on the wrong one.

use crate::recall::MARKER;

/// Fewer words is an explicit order ("look at this image", "send the message"): the agent acts on it as typed.
const MIN_WORDS: usize = 12;

/// The note for `prompt`, or none for a short order or a command (`/name`).
pub fn note(prompt: &str) -> Option<String> {
    let prompt = prompt.split_once(MARKER).map_or(prompt, |(typed, _)| typed).trim();
    if prompt.starts_with('/') || vcx_model::view::is_agent_message(prompt) || prompt.split_whitespace().count() < MIN_WORDS {
        return None;
    }
    Some(format!(
        "{MARKER} Act on clear or confirmed requests. Choose routine implementation details yourself. \
         If the intended outcome is unclear even at 90% confidence, restate it in French with English technical \
         keywords and ask one question before acting on the ambiguous part. Continue independent work."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_to_restate_a_request_of_a_line_or_more() {
        let prompt = "add a hook to VCX that makes every agent say back what I asked when it is not sure";

        let note = note(prompt);

        assert!(note.is_some_and(|note| note.starts_with(MARKER)));
    }

    #[test]
    fn leaves_a_short_explicit_order_as_typed() {
        assert_eq!(note("look at this image"), None);
        assert_eq!(note("vas-y, c'est parfait"), None);
    }

    #[test]
    fn a_relay_or_a_note_after_a_short_confirmation_needs_no_restatement() {
        let relay = r#"codex from [Another window]: "I have finished reviewing the changes and found no further issues to report.""#;
        let answer = format!("oui\n{MARKER} this answers the Next shown about changing several files in the project");

        assert_eq!(note(relay), None);
        assert_eq!(note(&answer), None);
    }

    #[test]
    fn leaves_a_command_as_typed() {
        let command = "/spawn ~/self/my-apps a long prompt for the new session with many words in it";

        assert_eq!(note(command), None);
    }
}
