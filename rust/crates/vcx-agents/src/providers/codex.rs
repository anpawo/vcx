//! Codex: `codex app-server` answers the session's requests itself, so its connection is the agent process alone.

mod background;
mod identity;

use crate::background::Background;
use crate::connection::{AgentConnection, Plan, SignedIn};
use crate::rpc::{Agent, AgentError, Incoming};
use serde_json::{Value, json};
use std::io;
use std::time::Duration;
use tokio::sync::mpsc;

pub type Connection = Agent;

const HOOK_LOOKUP_TIMEOUT: Duration = Duration::from_millis(250);

fn supplies_rules(hooks: &Value) -> bool {
    hooks["data"].as_array().into_iter().flatten().flat_map(|group| group["hooks"].as_array().into_iter().flatten()).any(|hook| {
        hook["eventName"] == "sessionStart" && hook["command"] == "cat ~/.claude/RULES.md"
            && hook["source"] == "user" && hook["enabled"] == true && hook["trustStatus"] == "trusted"
            && hook["matcher"].is_null() && hook["async"] == false && hook["additionalContextLimit"].is_null()
    })
}

// Keep the mapped import unless this account's startup hook supplies the same file.
async fn deduplicate_rules(agent: &Agent, params: &mut Value) {
    let Some(text) = params["developerInstructions"].as_str() else { return };
    let path = vcx_config::homes::home_directory().join(".claude/RULES.md");
    let header = format!("Instructions from {}:\n", path.display());
    if !text.contains(&header) {
        return;
    }
    let Ok(body) = std::fs::read_to_string(path) else { return };
    let section = format!("{header}{body}\n\n");
    if !text.contains(&section) {
        return;
    }
    let query = json!({"cwds": [params["cwd"]]});
    if agent.request("hooks/list", query, HOOK_LOOKUP_TIMEOUT).await.is_ok_and(|hooks| supplies_rules(&hooks)) {
        params["developerInstructions"] = text.replacen(&section, "", 1).into();
    }
}

impl AgentConnection for Agent {
    const SIGNED_IN: Option<SignedIn> = Some(identity::signed_in);
    const PLAN: Option<Plan> = Some(identity::plan);
    const FROZEN_DURING_TURN: bool = true;
    const BACKGROUND: Option<&'static Background> = Some(&background::BACKGROUND);

    async fn request(&self, method: &str, mut params: Value, timeout: Duration) -> Result<Value, AgentError> {
        if method == "thread/start" {
            deduplicate_rules(self, &mut params).await;
        }
        Agent::request(self, method, params, timeout).await
    }

    fn notify(&self, method: &str, params: Option<Value>) -> Result<(), AgentError> {
        Agent::notify(self, method, params)
    }

    fn respond(&self, id: &Value, result: Value) -> Result<(), AgentError> {
        Agent::respond(self, id, result)
    }

    /// Codex hears the error itself.
    fn reject(&self, id: &Value, code: i64, message: &str) -> Result<(), AgentError> {
        Agent::reject(self, id, code, message)
    }

    fn freeze(&self) -> Option<Value> {
        Agent::freeze(self).map(|agent| json!({"agent": agent}))
    }

    fn adopt(state: &Value, _environment: Option<Vec<(String, String)>>) -> io::Result<(Self, mpsc::UnboundedReceiver<Incoming>)> {
        Agent::adopt(&state["agent"])
    }

    fn is_closed(&self) -> bool {
        Agent::is_closed(self)
    }

    fn close(&self) {
        Agent::close(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_trusted_unconditional_startup_hook_supplies_the_rules() {
        let hook = json!({"eventName":"sessionStart", "command":"cat ~/.claude/RULES.md", "source":"user",
                          "enabled":true, "trustStatus":"trusted", "async":false});
        let listed = |value: Value| json!({"data":[{"hooks":[value]}]});

        assert!(supplies_rules(&listed(hook.clone())));
        for (field, value) in [("enabled", json!(false)), ("trustStatus", json!("modified")), ("matcher", json!("resume")),
                               ("async", json!(true)), ("additionalContextLimit", json!(100)), ("command", json!("cat other"))] {
            let mut changed = hook.clone();
            changed[field] = value;
            assert!(!supplies_rules(&listed(changed)));
        }
    }
}
