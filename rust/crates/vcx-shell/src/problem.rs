//! What a popup says when something fails: what VCX was doing, why it failed, and what to do about it.

use crate::machine;
use serde_json::{Value, json};
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use vcx_proto::{Client, Error};

/// A worker that is not stuck lists its sessions at once.
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
const LOG_FILE: &str = "problems.log";
const RUNTIME_FOLDER: &str = "runtime";
pub(crate) const OPEN_SESSION: &str = "open this session";

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Problem {
    pub title: String,
    pub detail: String,
}

impl Problem {
    pub fn new(title: impl Into<String>, detail: impl Into<String>) -> Self {
        Self { title: title.into(), detail: detail.into() }
    }

    pub fn notice(&self) -> Value {
        json!({"type": "notice", "text": self.title, "detail": self.detail})
    }
}

impl From<String> for Problem {
    fn from(title: String) -> Self {
        Self::new(title, "")
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.title)?;
        if self.detail.is_empty() { Ok(()) } else { write!(f, " {}", self.detail.replace('\n', " ")) }
    }
}

/// What the worker says about itself once a request got no answer.
#[derive(Debug, PartialEq)]
pub(crate) enum Worker {
    /// It answers, with the actions it has not finished; none are told by a worker of an older build.
    Answers(Option<Vec<(String, u64)>>),
    Silent,
    Unasked,
}

impl Worker {
    pub(crate) fn probe(client: &Client, session_id: &str) -> Self {
        let Ok(reply) = client.request("list", json!({}), PROBE_TIMEOUT) else { return Self::Silent };
        let sessions = reply.get("sessions").and_then(Value::as_array);
        let session = sessions.into_iter().flatten().find(|session| session["sessionId"].as_str().is_some_and(|id| id.eq_ignore_ascii_case(session_id)));
        let unfinished = session.and_then(|session| session["unfinished"].as_array());
        Self::Answers(unfinished.map(|actions| actions.iter().filter_map(|action| Some((action["action"].as_str()?.to_owned(), action["seconds"].as_u64()?))).collect()))
    }

    fn says(&self) -> String {
        match self {
            Self::Answers(Some(actions)) if actions.is_empty() => "The worker still runs and has finished it since: nothing to do again.".into(),
            Self::Answers(Some(actions)) => {
                let listed: Vec<String> = actions.iter().map(|(action, seconds)| format!("{} ({seconds} s)", doing(action))).collect();
                format!("The worker still runs. Not finished, oldest first: {}. It may still finish: look before doing it again.", listed.join(", "))
            }
            Self::Answers(None) => "The worker still runs, so this may still finish: look before doing it again.".into(),
            Self::Silent => "The worker answers nothing at all: it is stuck, or gets no CPU.".into(),
            Self::Unasked => String::new(),
        }
    }
}

/// A worker action in words, after "to".
pub(crate) fn doing(action: &str) -> &str {
    match action {
        "send" => "send your message",
        "sendNow" => "send the waiting messages now",
        "unsend" => "take back a waiting message",
        "stop" => "stop the turn",
        "answer" => "pass your answer to the agent",
        "command" => "run your / command",
        "checkpoint" => "save the draft",
        "setModel" => "change the model",
        "moveDirectory" => "change the folder",
        "switchThread" => "switch conversation",
        "searchSaved" => "search the saved conversations",
        "linkedReport" => "record a linked session's report",
        "refreshProviders" => "refresh the providers",
        "refreshCatalog" => "refresh the model list",
        "refreshUsage" => "refresh the usage limits",
        "refreshRepository" => "refresh the git status",
        "refreshTodos" => "mark the task of a done todo",
        "refreshCapabilities" => "refresh the skills and tools",
        "close" => "save and end this session",
        other => other,
    }
}

/// What a refusal's code means for him, when its message does not say it.
fn meaning(code: &str) -> &'static str {
    match code {
        "busy" => "Too much is already waiting on the worker: try again once it has caught up.",
        "staleLease" => "Another VCX window took this session over: use that one, or reopen the session here.",
        "closed" | "unknownSession" => "The session has ended on its worker: reopen it with /resume.",
        "protocolMismatch" | "handshakeRequired" | "unknownMethod" => "The app and the worker run different builds: reopen the window to bring them together.",
        "sequenceGap" | "sequenceConflict" | "alreadyAccepted" | "invalidAction" => "The app and the worker disagree on what was sent: check whether it went through before doing it again.",
        "snapshotTooLarge" => "VCX tries again by itself; the conversation is kept.",
        _ => "",
    }
}

/// Why VCX could not do `task`, `waited` after asking the worker.
pub(crate) fn failed(task: &str, error: &Error, waited: Duration, worker: &Worker) -> Problem {
    let trying = format!("VCX was trying to {task}.");
    match error {
        Error::Timeout => Problem::new(
            format!("No answer after {} s: VCX was trying to {task}", waited.as_secs()),
            lines(&[&worker.says(), &format!("Mac load {:.0} for {} cores, busiest: {}.", machine::load(), std::thread::available_parallelism().map_or(1, usize::from), machine::busiest().join(", "))]),
        ),
        Error::Fault(fault) => Problem::new(&fault.message, lines(&[&trying, meaning(&fault.code)])),
        error => Problem::new(error.to_string(), lines(&[&trying, "The connection to the session's worker failed."])),
    }
}

pub(crate) fn lines(parts: &[&str]) -> String {
    parts.iter().filter(|part| !part.is_empty()).copied().collect::<Vec<_>>().join("\n")
}

/// Keeps the problem in `problems.log`, beside the runtime folder of the worker's `socket`.
pub(crate) fn log(socket: &Path, session_id: &str, problem: &Problem) {
    if let Some(path) = log_path(socket) {
        machine::log(&path, &format!("{}\t{session_id}\t{problem}\n", machine::stamp()));
    }
}

/// None for a socket outside a state folder, as in a check.
fn log_path(socket: &Path) -> Option<PathBuf> {
    let runtime = socket.parent().filter(|folder| folder.ends_with(RUNTIME_FOLDER))?;
    Some(runtime.with_file_name(LOG_FILE))
}

#[cfg(test)]
mod tests {
    use super::*;
    use vcx_proto::Fault;

    #[test]
    fn a_timeout_names_the_action_the_wait_and_what_the_worker_has_not_finished() {
        let worker = Worker::Answers(Some(vec![("refreshCapabilities".into(), 130), ("send".into(), 120)]));

        let problem = failed(doing("send"), &Error::Timeout, Duration::from_secs(120), &worker);

        assert_eq!(problem.title, "No answer after 120 s: VCX was trying to send your message");
        assert!(problem.detail.contains("refresh the skills and tools (130 s), send your message (120 s)"), "{}", problem.detail);
        assert!(problem.detail.contains("\nMac load "), "{}", problem.detail);
    }

    #[test]
    fn a_refusal_keeps_the_workers_words_and_adds_what_was_asked_and_what_to_do() {
        let refusal = Error::Fault(Fault { code: "busy".into(), message: "Too many pending session actions.".into() });

        let problem = failed(doing("stop"), &refusal, Duration::ZERO, &Worker::Unasked);

        assert_eq!(problem.title, "Too many pending session actions.");
        assert_eq!(problem.detail, "VCX was trying to stop the turn.\nToo much is already waiting on the worker: try again once it has caught up.");
    }

    #[test]
    fn logs_beside_the_runtime_folder_only() {
        let paths = ["/state/runtime/a.sock", "/tmp/check/a.sock"].map(|socket| log_path(Path::new(socket)));

        assert_eq!(paths, [Some(PathBuf::from("/state/problems.log")), None]);
    }
}
