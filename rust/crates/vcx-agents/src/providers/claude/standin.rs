//! Answers for a conversation whose claude is stopped, so his phone still reaches it. A claude that ends archives its
//! Remote Control session, and the phone then says "Can't reach your computer". While it sleeps, VCX reopens that
//! session and sends the heartbeat of its worker; opening it on the phone, or writing to it, starts claude again.

use super::{ClaudeConnection, api, history, remote};
use serde_json::{Value, json};
use std::process::Stdio;
use std::rc::Rc;
use std::time::Duration;

/// The API asks for a heartbeat every 20 s (`heartbeat_interval_seconds`).
const HEARTBEAT: Duration = Duration::from_secs(20);
/// A claude archives its session as it ends, so the session is reopened only once the process is gone.
const EXIT_POLL: Duration = Duration::from_millis(200);
const EXIT_POLLS: usize = 50;
const RETRY_FIRST: Duration = Duration::from_secs(2);
const RETRY_MOST: Duration = Duration::from_secs(60);

/// The phone session kept reachable, by its route id, and the login that closes it with the window.
pub(super) struct Standin {
    pub session: String,
    pub token: Option<String>,
}

/// What an event asks of a claude that is stopped.
#[derive(Debug, PartialEq)]
pub(super) enum Call {
    Wake,
    /// Something archived the session: him, or the claude just stopped, whose event can come after VCX reopened it.
    Archived,
}

/// The name a client gave the session.
pub(super) fn renamed(event: &Value) -> Option<&str> {
    let request = &event["payload"]["request"];
    (event["source"] == "client" && event["event_type"] == "control_request" && request["subtype"] == "rename_session").then(|| request["title"].as_str())?
}

pub(super) fn call(event: &Value) -> Option<Call> {
    let request = &event["payload"]["request"];
    if event["source"] != "client" {
        return None;
    }
    match (event["event_type"].as_str()?, request["subtype"].as_str().unwrap_or_default()) {
        ("user", _) => remote::sent(event).map(|_| Call::Wake),
        // The phone opens a connected session with it.
        ("control_request", "initialize") => Some(Call::Wake),
        // Claude hands the new name to the session's title as it starts.
        ("control_request", "rename_session") => Some(Call::Wake),
        ("control_request", "end_session") => Some(Call::Archived),
        _ => None,
    }
}

/// Keeps the session until claude runs again, the window closes or he archives it.
pub(super) async fn keep(connection: Rc<ClaudeConnection>, generation: u64, stopped: Option<i32>) {
    let mut wait = RETRY_FIRST;
    exited(stopped).await;
    // Read while the session is still closed, so nothing he sends once it is open is missed.
    let mut last = remote::position(&connection).await;
    while let Some(session) = kept(&connection, generation) {
        if let Some(token) = remote::token(&connection).await
            && let Some(worker) = Worker::open(&token, &session).await
        {
            if let Some(standin) = connection.standin.borrow_mut().as_mut() {
                standin.token = Some(token);
            }
            let called = tokio::select! {
                () = worker.beat() => None,
                called = remote::listen(&connection, generation, &session, &mut last) => called.flatten(),
            };
            match called {
                Some(Call::Wake) if connection.wake(true).await.is_ok() => return,
                Some(Call::Archived) if remote::archived(&connection, &session).await => {
                    connection.standin.borrow_mut().take();
                    connection.phone_left.set(true);
                    return;
                }
                _ => {}
            }
            wait = RETRY_FIRST;
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(RETRY_MOST);
    }
}

/// Stands in for a claude an older VCX put to sleep: the phone session is the one its transcript last names.
pub(super) async fn recall(connection: Rc<ClaudeConnection>) {
    let generation = connection.generation.get();
    let session = {
        let _starting = connection.starting.lock().await;
        connection.restore_transcript().await;
        let transcript = history::read(connection.stream.borrow().session_id(), &connection.options.paths.config);
        transcript.and_then(|transcript| last_session(&transcript))
    };
    if connection.current(generation) && !connection.running() {
        connection.stand_in(session, None);
    }
}

fn last_session(transcript: &str) -> Option<String> {
    let named = transcript.lines().rev().filter(|line| line.contains(r#""bridge-session""#)).filter_map(|line| serde_json::from_str::<Value>(line).ok());
    named.filter(|line| line["type"] == "bridge-session").find_map(|line| remote::route_id(line["bridgeSessionId"].as_str()?))
}

fn kept(connection: &ClaudeConnection, generation: u64) -> Option<String> {
    let asleep = connection.current(generation) && !connection.running();
    connection.standin.borrow().as_ref().filter(|_| asleep).map(|standin| standin.session.clone())
}

async fn exited(pid: Option<i32>) {
    let Some(pid) = pid else { return };
    for _ in 0..EXIT_POLLS {
        // SAFETY: signal 0 only asks whether the process is there.
        if unsafe { libc::kill(pid, 0) } != 0 {
            return;
        }
        tokio::time::sleep(EXIT_POLL).await;
    }
}

/// The session's worker, as the API knows one: a newer one (claude's) ends its heartbeats.
struct Worker {
    token: String,
    url: String,
    beat: String,
}

impl Worker {
    async fn open(token: &str, session: &str) -> Option<Self> {
        let url = remote::session_url(session);
        // Refused when the session is open already.
        let _ = api::post(token, &format!("{url}/unarchive"), "{}").await;
        let opened = api::post(token, &format!("{url}/bridge"), "{}").await?;
        let beat = json!({"session_id": session, "worker_epoch": opened["worker_epoch"]}).to_string();
        let worker = Self { token: opened["worker_jwt"].as_str()?.to_owned(), url: format!("{url}/worker/heartbeat"), beat };
        api::post(&worker.token, &worker.url, &worker.beat).await.map(|_| worker)
    }

    /// Returns once a heartbeat is refused or lost.
    async fn beat(&self) {
        loop {
            tokio::time::sleep(HEARTBEAT).await;
            if api::post(&self.token, &self.url, &self.beat).await.is_none() {
                return;
            }
        }
    }
}

/// Archives the session with its window, as a running claude does when it ends. curl outlives the worker, which may
/// be ending too.
pub(super) fn archive(standin: &Standin) {
    use std::io::Write;
    let Some(token) = &standin.token else { return };
    let mut curl = std::process::Command::new(api::CURL);
    curl.args(api::ARGUMENTS).args(api::POST).args(["{}", &format!("{}/archive", remote::session_url(&standin.session))]);
    if let Ok(mut child) = curl.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
        && let Some(mut input) = child.stdin.take()
    {
        let _ = input.write_all(api::authorization(token).as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(source: &str, kind: &str, payload: Value) -> Value {
        json!({"sequence_num": "4", "source": source, "event_type": kind, "payload": payload})
    }

    #[test]
    fn reads_the_newest_phone_session_a_transcript_names() {
        let transcript = [
            json!({"type": "bridge-session", "bridgeSessionId": "session_01Old"}), json!({"type": "bridge-session", "bridgeSessionId": "session_01New"}),
            json!({"type": "user", "message": {"content": "a \"bridge-session\" line"}}),
        ].map(|line| line.to_string()).join("\n");

        assert_eq!([last_session(&transcript), last_session("{}")], [Some("cse_01New".into()), None]);
    }

    #[test]
    fn a_stopped_claude_starts_when_the_phone_opens_or_writes_and_hears_of_an_archive() {
        let request = |subtype: &str| json!({"type": "control_request", "request": {"subtype": subtype}});
        let prompt = json!({"type": "user", "uuid": "P", "client_platform": "ios", "message": {"content": "hello"}});

        let calls = [
            event("client", "control_request", request("initialize")), event("client", "user", prompt.clone()), event("client", "control_request", request("end_session")),
            event("worker", "user", prompt), event("client", "control_request", request("set_model")), event("client", "control_request", request("rename_session")),
        ].map(|event| call(&event));

        assert_eq!(calls, [Some(Call::Wake), Some(Call::Wake), Some(Call::Archived), None, None, Some(Call::Wake)]);
    }

    #[test]
    fn reads_the_name_a_client_gives_the_session_and_not_the_one_its_worker_reports() {
        let request = json!({"type": "control_request", "request": {"subtype": "rename_session", "title": "Trip budget"}});

        let names = [event("client", "control_request", request.clone()), event("worker", "control_request", request)];

        assert_eq!([renamed(&names[0]), renamed(&names[1])], [Some("Trip budget"), None]);
    }
}
