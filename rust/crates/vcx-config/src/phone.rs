//! The conversations taken over from Claude's phone server (`claude remote-control`): one file per Claude session id
//! in the worker's state, holding the Remote Control session it answers on his phone, then the pid of the server's own
//! claude, kept frozen. It outlives the window's process, so each claude started for the conversation goes on in the
//! same phone session.

use std::path::{Path, PathBuf};

fn file(worker_state: &Path, session: &str) -> Option<PathBuf> {
    // The id names a file.
    uuid::Uuid::parse_str(session).ok().map(|id| worker_state.join("phone").join(id.to_string()))
}

pub fn remember(worker_state: &Path, session: &str, remote: &str, server: i32) -> Result<(), String> {
    let file = file(worker_state, session).ok_or_else(|| format!("{session} is not a session id."))?;
    crate::private_folder(&worker_state.join("phone"))?;
    crate::write_private(&file, format!("{remote}\n{server}").as_bytes())
}

/// The Remote Control session of a conversation started on his phone.
pub fn remote(worker_state: &Path, session: &str) -> Option<String> {
    let kept = std::fs::read_to_string(file(worker_state, session)?).ok()?;
    kept.lines().next().filter(|remote| !remote.is_empty()).map(str::to_owned)
}

/// The server's frozen claude; its pid may be another process's by now.
pub fn server(worker_state: &Path, session: &str) -> Option<i32> {
    std::fs::read_to_string(file(worker_state, session)?).ok()?.lines().nth(1)?.parse().ok().filter(|pid| *pid > 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_phone_session_of_a_conversation_taken_over_and_of_no_other() {
        let state = std::env::temp_dir().join(format!("vcx-phone-{}", uuid::Uuid::new_v4().simple()));
        let (taken, other) = ("e78322a0-b503-5b53-bb0f-842655850a96", "b88c8837-0b38-5a88-8cc3-e5cb6ea56b8d");
        crate::private_folder(&state).unwrap();

        remember(&state, taken, "session_01K8", 42).unwrap();

        let found = [taken, other, "../phone"].map(|session| (remote(&state, session), server(&state, session)));
        std::fs::remove_dir_all(&state).unwrap();
        assert_eq!(found, [(Some("session_01K8".into()), Some(42)), (None, None), (None, None)]);
    }
}
