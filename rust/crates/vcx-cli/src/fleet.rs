//! The windows `--sessions` lists, read from the Fleet records the app writes (`<state>/fleet/<pid>.json`),
//! so the list needs no running app.

use serde_json::Value;
use std::fs;
use std::path::Path;
use vcx_config::process::alive;


#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    pub id: String,
    pub provider: String,
    pub state: String,
    pub cwd: String,
    pub name: String,
}

/// The windows of every app process still running, by id.
pub fn list(folder: &Path) -> Vec<Listed> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let Some(root) = fs::read(entry.path()).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok()) else { continue };
        let Some(pid) = root["pid"].as_i64().and_then(|pid| i32::try_from(pid).ok()) else { continue };
        if !alive(pid, root["startedAt"].as_u64()) {
            continue;
        }
        for session in root["sessions"].as_array().into_iter().flatten() {
            let text = |key: &str| session[key].as_str().unwrap_or_default().to_owned();
            found.push(Listed {
                id: text("sessionId"),
                provider: provider(session["threadId"].as_str()).to_owned(),
                state: session["state"].as_str().unwrap_or("?").to_owned(),
                cwd: text("cwd"),
                name: session["name"].as_str().map_or_else(|| vcx_config::name::window(session["context"].as_str(), None, session["prompt"].as_str()), str::to_owned),
            });
        }
    }
    found.sort_by(|a, b| a.id.cmp(&b.id));
    found
}

/// The provider a thread id names (`claude:…`); a Codex thread has no prefix.
pub fn provider(thread: Option<&str>) -> &'static str {
    let thread = thread.unwrap_or_default();
    vcx_config::Provider::of_thread(thread).name()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_provider_from_the_thread_prefix() {
        assert_eq!([provider(Some("claude:x")), provider(Some("qwen:y")), provider(Some("agy:z")), provider(Some("019a")), provider(None)], ["claude", "qwen", "agy", "codex", "codex"]);
    }
}
