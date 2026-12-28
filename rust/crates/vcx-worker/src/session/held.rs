//! Whether the app holds this session's next tool call while the Mac is saturated: `hold.json`, which it writes
//! (`vcx-app/src/hold.rs`), names the session as one of its `PreToolUse` hooks starts, and that hook has not ended.

use super::{Object, Session, text};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;
use vcx_config::Provider;

const HOLD_FILE: &str = "hold.json";

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Held {
    reason: String,
    /// The hooks started while the app held the session: only the one that waits stays here.
    hooks: HashSet<String>,
}

impl Held {
    pub(super) fn reason(&self) -> Option<&str> {
        (!self.hooks.is_empty()).then_some(self.reason.as_str())
    }

    pub(super) fn clear(&mut self) {
        self.hooks.clear();
    }
}

impl Session {
    pub(super) fn call_hook_started(&mut self, params: &Object) {
        let Some(id) = text(params, "id") else { return };
        let Some(reason) = self.thread_id.as_deref().and_then(|thread| hold_reason(Path::new(&self.state_directory), Provider::session_id(thread))) else { return };
        self.held.reason = reason;
        self.held.hooks.insert(id.to_owned());
    }

    pub(super) fn call_hook_ended(&mut self, params: &Object) {
        if let Some(id) = text(params, "id") {
            self.held.hooks.remove(id);
        }
    }
}

fn hold_reason(state: &Path, session: &str) -> Option<String> {
    let hold: Value = serde_json::from_slice(&std::fs::read(state.join(HOLD_FILE)).ok()?).ok()?;
    let listed = hold["sessions"].as_array()?.iter().filter_map(Value::as_str).any(|one| one.eq_ignore_ascii_case(session));
    listed.then(|| hold["reason"].as_str().unwrap_or_default().to_owned())
}
