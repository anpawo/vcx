//! What he sends from his phone, shown as soon as Anthropic has it. claude hands a Remote Control prompt over only once
//! its files are downloaded and the model answers it, or takes it in mid-turn (23/12/2026: 11 s then 32 s for a photo,
//! 52 s mid-turn), so the prompt is read from the session's own event stream; claude's copy stays the fallback.

use super::stream::{remote_content, save_image};
use super::standin::{self, Call};
use super::{ClaudeConnection, api, history};
use crate::Object;
use crate::shape::text;
use serde_json::{Value, json};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};

const API: &str = "https://api.anthropic.com";
/// How often claude's registry file is read until Remote Control has given the session its id.
const REGISTRY_POLL: Duration = Duration::from_secs(1);
/// The stream sends a keepalive every 10 s or so; a silence this long is a dead connection.
const SILENCE: Duration = Duration::from_secs(35);
const RETRY_FIRST: Duration = Duration::from_secs(1);
const RETRY_MOST: Duration = Duration::from_secs(60);
const CONNECT_SECONDS: &str = "4";
const LIST_SECONDS: &str = "10";
/// One try at a photo; a download that hangs is dropped for a new one.
const FILE_SECONDS: &str = "15";
const FILE_RETRIES: &str = "2";
/// The newest events a prompt just taken over is looked for in: his, then what the frozen claude wrote.
const TAKEN_EVENTS: &str = "30";

/// A prompt another client of the session sent, as the stream carries it.
#[derive(Debug, PartialEq)]
pub(super) struct Sent {
    id: String,
    message: Object,
    files: Vec<File>,
}

#[derive(Debug, PartialEq)]
struct File {
    id: String,
    name: String,
    image: bool,
}

/// Follows the session of the process `generation` for as long as that process is the connection's.
pub(super) async fn follow(connection: Rc<ClaudeConnection>, generation: u64) {
    let (mut last, mut wait) = (None, RETRY_FIRST);
    while connection.current(generation) && connection.running() {
        let Some(session) = session(&connection) else {
            tokio::time::sleep(REGISTRY_POLL).await;
            continue;
        };
        if listen(&connection, generation, &session, &mut last).await.is_some() {
            wait = RETRY_FIRST;
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(RETRY_MOST);
    }
}

pub(super) fn session_url(session: &str) -> String {
    format!("{API}/v1/code/sessions/{session}")
}

/// The API's name for the session: claude's registry has it as `session_…`, the events route takes `cse_…`.
pub(super) fn session(connection: &ClaudeConnection) -> Option<String> {
    let pid = connection.process.borrow().as_ref()?.pid?;
    let file = std::fs::read(connection.options.paths.sessions.join(format!("{pid}.json"))).ok()?;
    route_id(serde_json::from_slice::<Value>(&file).ok()?["bridgeSessionId"].as_str()?)
}

/// Another claude took the Remote Control session from this one.
pub(super) fn lost(message: &Object) -> bool {
    text(message, "subtype") == Some("bridge_state") && text(message, "state") == Some("failed") && text(message, "failure_kind") == Some("ended_elsewhere")
}

/// Ends the phone server's frozen claude with the window it stood in for, so the server is free to start another.
pub(super) fn release(worker_state: &Path, session: &str) {
    let (Some(pid), Some(remote)) = (vcx_config::phone::server(worker_state, session), vcx_config::phone::remote(worker_state, session)) else { return };
    let Ok(listed) = std::process::Command::new("/bin/ps").args(["-ww", "-o", "args=", "-p", &pid.to_string()]).output() else { return };
    if route_id(&remote).is_some_and(|id| String::from_utf8_lossy(&listed.stdout).split_whitespace().any(|word| word == id)) {
        // SAFETY: a signal to a process just read as the server's claude for this very session.
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
}

pub(super) fn route_id(id: &str) -> Option<String> {
    let bare = id.strip_prefix("session_").or_else(|| id.strip_prefix("cse_"))?;
    (!bare.is_empty() && bare.bytes().all(|byte| byte.is_ascii_alphanumeric())).then(|| format!("cse_{bare}"))
}

pub(super) async fn token(connection: &ClaudeConnection) -> Option<String> {
    api::access_token(connection.options.profile.as_deref(), &connection.options.paths.config).await
}

/// Reads the stream until it ends or goes silent; `None` when it never opened. `last` is the newest event read, so a
/// new connection goes on from there. The call is what ended it: one to a claude that is stopped.
pub(super) async fn listen(connection: &Rc<ClaudeConnection>, generation: u64, session: &str, last: &mut Option<u64>) -> Option<Option<Call>> {
    let token = token(connection).await?;
    let events = format!("{}/events", session_url(session));
    if last.is_none() {
        *last = Some(newest(&token, &events).await?);
    }
    let url = format!("{events}/stream?from_sequence_num={}", last.unwrap_or_default());
    let mut curl = api::get(&token, &["-N", "-f", "--connect-timeout", CONNECT_SECONDS, "-H", "anthropic-version: 2023-06-01", "-H", "Accept: text/event-stream"], &url).await.ok()?;
    let mut lines = BufReader::new(curl.stdout.take()?).lines();
    let mut opened = None;
    while let Ok(Ok(Some(line))) = tokio::time::timeout(SILENCE, lines.next_line()).await {
        if !connection.current(generation) {
            break;
        }
        opened = Some(None);
        let Some(event) = line.strip_prefix("data: ").and_then(|data| serde_json::from_str::<Value>(data).ok()) else { continue };
        if let Some(number) = sequence(&event) {
            *last = Some(number);
        }
        if let Some(sent) = sent(&event) {
            show(connection, sent);
        }
        // A claude that runs reports it itself.
        if let Some(name) = standin::renamed(&event).filter(|_| !connection.running()) {
            connection.emit("vcx/renamed", json!({"name": name}));
        }
        if let Some(call) = standin::call(&event).filter(|_| !connection.running()) {
            return Some(Some(call));
        }
    }
    opened
}

pub(super) async fn archived(connection: &ClaudeConnection, session: &str) -> bool {
    let read = async {
        let token = token(connection).await?;
        let answer = fetched(&token, &session_url(session)).await?;
        Some(status(&answer) == Some("archived"))
    };
    read.await.unwrap_or(false)
}

fn status(answer: &Value) -> Option<&str> {
    ["/session/status", "/response_shape/status", "/status"].iter().find_map(|path| answer.pointer(path)?.as_str())
}

async fn fetched(token: &str, url: &str) -> Option<Value> {
    let arguments = ["-f", "--connect-timeout", CONNECT_SECONDS, "--max-time", LIST_SECONDS, "-H", "anthropic-version: 2023-06-01"];
    let output = api::get(token, &arguments, url).await.ok()?.wait_with_output().await.ok()?;
    serde_json::from_slice(&output.stdout).ok()
}

/// Where the kept session's events stand now.
pub(super) async fn position(connection: &ClaudeConnection) -> Option<u64> {
    let session = connection.standin.borrow().as_ref()?.session.clone();
    newest(&token(connection).await?, &format!("{}/events", session_url(&session))).await
}

/// The number of the session's newest event: what came before is in the chat already.
async fn newest(token: &str, events: &str) -> Option<u64> {
    Some(latest(token, events, "1").await?.first().and_then(sequence).unwrap_or(0))
}

/// The session's last `count` events, the newest first.
async fn latest(token: &str, events: &str, count: &str) -> Option<Vec<Value>> {
    fetched(token, &format!("{events}?limit={count}&sort_order=desc")).await?["data"].as_array().cloned()
}

/// The prompt as his phone sent it.
pub(super) struct Taken {
    pub id: String,
    pub words: String,
    pub photos: Vec<Value>,
}

/// The phone's own copy of the prompt, one of `pieces` beside VCX's notes, that a window opens with when it takes a phone session over: the hook
/// that opened the window has its words alone, not its photos. Sent under another id than the phone's, the message
/// shows twice there: as he sent it, and as claude reports it.
pub(super) async fn taken(connection: &Rc<ClaudeConnection>, pieces: &[Value]) -> Option<Taken> {
    let session = route_id(&connection.phone_session()?)?;
    let token = token(connection).await?;
    let events = latest(&token, &format!("{}/events", session_url(&session)), TAKEN_EVENTS).await?;
    let prompt = same_prompt(&events, pieces)?;
    // claude takes an id its transcript holds for a prompt already answered.
    let transcript = history::read(connection.stream.borrow().session_id(), &connection.options.paths.config).unwrap_or_default();
    if transcript.contains(&prompt.id) {
        return None;
    }
    let photos = files(connection, &token, &prompt.files).await.into_iter().map(|(piece, _)| piece).collect();
    Some(Taken { words: said(&prompt.message), id: prompt.id, photos })
}

fn same_prompt(events: &[Value], pieces: &[Value]) -> Option<Sent> {
    events.iter().filter_map(sent).find(|sent| {
        let words = said(&sent.message);
        pieces.iter().any(|piece| piece["text"].as_str().is_some_and(|text| text.trim() == words))
    })
}

fn said(message: &Object) -> String {
    let content = &message["message"]["content"];
    let blocks = content.as_array().into_iter().flatten().filter_map(|block| block["text"].as_str());
    content.as_str().into_iter().chain(blocks).collect::<Vec<_>>().join("\n").trim().to_owned()
}

fn sequence(event: &Value) -> Option<u64> {
    event["sequence_num"].as_str()?.parse().ok()
}

pub(super) fn sent(event: &Value) -> Option<Sent> {
    let payload = event["payload"].as_object().filter(|payload| event["source"] == "client" && text(payload, "type") == Some("user"))?;
    let answers_a_tool = payload.get("message")?["content"].as_array().is_some_and(|blocks| blocks.iter().any(|block| block["type"] == "tool_result"));
    // Without the app it was typed in, claude takes a message for another program's and not for his.
    if answers_a_tool || payload.get("isSynthetic") == Some(&Value::Bool(true)) || text(payload, "client_platform").is_none() {
        return None;
    }
    let files = payload.get("file_attachments").and_then(Value::as_array).into_iter().flatten().filter_map(|file| {
        // The id goes into a URL.
        let id = file["file_uuid"].as_str().filter(|id| uuid::Uuid::parse_str(id).is_ok())?;
        Some(File { id: id.to_owned(), name: file["file_name"].as_str().unwrap_or("file").to_owned(), image: file["is_image"] == true })
    });
    Some(Sent { id: text(payload, "uuid")?.to_owned(), message: payload.clone(), files: files.collect() })
}

fn named(file: &File) -> Value {
    json!({"type": "text", "text": format!("[{}] ", file.name)})
}

/// Shows the prompt at once with its files by name, then again with its photos.
fn show(connection: &Rc<ClaudeConnection>, sent: Sent) {
    let mut words = remote_content(&sent.message, &connection.options.paths.attachments);
    words.retain(|piece| piece["type"] != "text" || piece["text"].as_str().is_some_and(|text| !text.trim().is_empty()));
    let content = sent.files.iter().map(named).chain(words.iter().cloned()).collect();
    let effects = connection.stream.borrow_mut().remote_prompt(&sent.id, content, sent.files.is_empty());
    connection.apply(effects);
    if !sent.files.iter().any(|file| file.image) {
        return;
    }
    let connection = Rc::clone(connection);
    tokio::task::spawn_local(async move {
        let Some(token) = token(&connection).await else { return };
        let files = files(&connection, &token, &sent.files).await;
        let whole = files.iter().all(|(_, whole)| *whole);
        let pieces = files.into_iter().map(|(piece, _)| piece).chain(words).collect();
        let effects = connection.stream.borrow_mut().remote_prompt(&sent.id, pieces, whole);
        connection.apply(effects);
    });
}

/// Each file as the chat shows it: a photo downloaded, or its name; and whether that is all of it.
async fn files(connection: &ClaudeConnection, token: &str, files: &[File]) -> Vec<(Value, bool)> {
    let token: Rc<str> = token.into();
    let downloads: Vec<_> = files.iter().map(|file| {
        let (token, id, folder) = (Rc::clone(&token), file.id.clone(), connection.options.paths.attachments.clone());
        file.image.then(|| tokio::task::spawn_local(async move { photo(&token, &id, &folder).await }))
    }).collect();
    let mut pieces = Vec::new();
    for (file, download) in files.iter().zip(downloads) {
        let photo = match download {
            Some(download) => download.await.ok().flatten(),
            None => None,
        };
        let whole = photo.is_some();
        pieces.push((photo.unwrap_or_else(|| named(file)), whole));
    }
    pieces
}

async fn photo(token: &str, id: &str, folder: &Path) -> Option<Value> {
    let arguments = ["-f", "--connect-timeout", CONNECT_SECONDS, "--max-time", FILE_SECONDS, "--retry", FILE_RETRIES, "--retry-all-errors", "--retry-delay", "1"];
    let output = api::get(token, &arguments, &format!("{API}/api/oauth/files/{id}/content")).await.ok()?.wait_with_output().await.ok()?;
    if !output.status.success() {
        return None;
    }
    save_image(&output.stdout, extension(&output.stdout)?, folder).ok()
}

fn extension(data: &[u8]) -> Option<&'static str> {
    match data {
        [0xff, 0xd8, 0xff, ..] => Some("jpg"),
        [0x89, b'P', b'N', b'G', ..] => Some("png"),
        [b'G', b'I', b'F', b'8', ..] => Some("gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("webp"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "1157e75a-1448-4ace-8205-07f2c9ba238a";

    fn event(source: &str, payload: Value) -> Value {
        json!({"sequence_num": "23", "source": source, "payload": payload})
    }

    #[test]
    fn only_a_takeover_by_another_claude_loses_the_phone_session() {
        let state = |state, kind| crate::shape::object(json!({"type": "system", "subtype": "bridge_state", "state": state, "failure_kind": kind}));

        let read = [state("failed", "ended_elsewhere"), state("failed", "network"), state("connected", "")].map(|message| lost(&message));

        assert_eq!(read, [true, false, false]);
    }

    #[test]
    fn reads_a_phone_prompt_with_its_photo() {
        let event = event("client", json!({"type": "user", "uuid": "P", "client_platform": "android", "message": {"role": "user", "content": [{"type": "text", "text": "this one"}]},
            "file_attachments": [{"file_uuid": FILE, "file_name": "a.jpg", "is_image": true}, {"file_uuid": "../secret", "file_name": "b.jpg", "is_image": true}]}));

        let sent = sent(&event).unwrap();

        assert_eq!(sequence(&event), Some(23));
        assert_eq!((sent.id.as_str(), sent.files), ("P", vec![File { id: FILE.into(), name: "a.jpg".into(), image: true }]));
    }

    #[test]
    fn leaves_out_what_claude_wrote_and_what_is_no_prompt() {
        let prompt = json!({"type": "user", "uuid": "P", "client_platform": "android", "message": {"content": "hello"}});
        let mut synthetic = prompt.clone();
        synthetic["isSynthetic"] = json!(true);
        let mut unnamed = prompt.clone();
        unnamed.as_object_mut().unwrap().remove("client_platform");
        let result = json!({"type": "user", "uuid": "P", "client_platform": "android", "message": {"content": [{"type": "tool_result", "tool_use_id": "t"}]}});

        let read = [event("worker", prompt.clone()), event("client", synthetic), event("client", unnamed), event("client", result), event("client", json!({"type": "control_request"}))].map(|event| sent(&event));

        assert!(read.iter().all(Option::is_none));
        assert!(sent(&event("client", prompt)).is_some());
    }

    #[test]
    fn finds_the_phone_prompt_a_window_was_opened_with_beside_the_notes_vcx_adds() {
        let phone = |id: &str, content: Value| event("client", json!({"type": "user", "uuid": id, "client_platform": "ios", "message": {"content": content}}));
        let events = [phone("new", json!([{"type": "text", "text": "fix both\n"}])), event("worker", json!({"type": "user", "uuid": "copy", "message": {"content": "fix both"}})), phone("old", json!("hello"))];

        let found = ["fix both", "hello", "other"].map(|words| same_prompt(&events, &[json!({"type": "text", "text": words}), json!({"type": "text", "text": crate::notes::MARKER})]).map(|sent| sent.id));

        assert_eq!(found, [Some("new".into()), Some("old".into()), None]);
    }

    #[test]
    fn names_the_session_as_the_events_route_does() {
        let ids = ["session_01K8kSbx", "cse_01K8kSbx", "session_../x", "other"].map(route_id);

        assert_eq!(ids, [Some("cse_01K8kSbx".into()), Some("cse_01K8kSbx".into()), None, None]);
    }
}
