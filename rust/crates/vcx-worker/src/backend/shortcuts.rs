//! The commands that switch the session in one word: `/claude` to a provider, `/opus` to the newest model of that name.

use super::SessionBackend;
use super::commands::{CHANGING, latest_models};
use serde_json::Value;
use std::rc::Rc;
use vcx_config::Provider;

/// The provider `/word` switches to.
pub(super) fn target(word: &str) -> Option<Provider> {
    Provider::ALL.into_iter().find(|provider| provider.facts().shortcuts.contains(&word))
}

/// Whether `word` ends the model's name, its version aside: "opus" names claude-opus-5-5, "astra" gpt-6.3-astra.
fn names(id: &str, word: &str) -> bool {
    let version = |part: &&str| part.chars().all(|letter| letter.is_ascii_digit() || letter == '.');
    id.split('-').rfind(|part| !version(part)) == Some(word)
}

impl SessionBackend {
    /// Switches to `provider`, and to its newest model named `word` unless that is the provider's own name. The effort is
    /// the one given, else the one in use when the model has it, else the model's default. During a turn it waits.
    pub(super) async fn take_shortcut(self: &Rc<Self>, provider: Provider, word: &str, given: &str) -> Result<(), String> {
        let name = provider.facts().name;
        if word == name && !given.is_empty() {
            return Err(format!("/{word} takes nothing after it: use /model {name} to choose a model."));
        }
        if self.session.borrow().changing {
            return Err(CHANGING.into());
        }
        if self.session.borrow().busy || self.transferring.get() {
            *self.pending_command.borrow_mut() = Some(format!("/{word} {given}").trim_end().to_owned());
            self.session.borrow_mut().notice(&format!("Model change queued: {word} applies when the current turn ends."));
            return Ok(());
        }
        let in_use = self.session.borrow().effective_effort();
        self.take_provider(name).await?;
        if word == name {
            return Ok(());
        }
        let model = self.newest(word).ok_or_else(|| format!("{} lists no {word} model.", provider.facts().label))?;
        let efforts = self.efforts(&model);
        let effort = if given.is_empty() {
            let default = self.session.borrow().model_default_efforts.get(&model).and_then(Value::as_str).map(str::to_owned);
            in_use.filter(|effort| efforts.contains(effort)).or(default).or_else(|| efforts.first().cloned())
        } else if efforts.iter().any(|effort| effort == given) {
            Some(given.to_owned())
        } else {
            return Err(format!("/{word} takes an effort or nothing: {}.", efforts.join(", ")));
        };
        self.change_model(&model, effort).await
    }

    fn newest(&self, word: &str) -> Option<String> {
        let session = self.session.borrow();
        let runs = |id: &String| session.model_aliases.get(id).and_then(Value::as_str).unwrap_or(id).to_owned();
        latest_models(&session.models, &session.model_aliases).into_iter().find(|id| names(&runs(id), word))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_names_the_model_it_ends_whatever_the_version() {
        let named = [("claude-opus-5-5", "opus"), ("gpt-6.3-astra", "astra"), ("claude-haiku-4-5-20251001", "haiku")].map(|(id, word)| names(id, word));
        let others = [("gpt-6.3-astra-mini", "astra"), ("claude-opus-5-5", "claude"), ("gpt-6.2", "opus")].map(|(id, word)| names(id, word));

        assert_eq!((named, others), ([true; 3], [false; 3]));
    }

    #[test]
    fn no_two_commands_share_a_shortcut() {
        let mut words: Vec<&str> = Provider::ALL.into_iter().flat_map(|provider| provider.facts().shortcuts).copied().collect();
        let count = words.len();
        words.sort_unstable();
        words.dedup();

        assert_eq!(words.len(), count);
    }
}
