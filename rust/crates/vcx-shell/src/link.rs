//! The connection to one session's runtime worker, on its own thread so a slow reply never holds up the display.

use crate::problem::{self, OPEN_SESSION, Problem, Worker};
use crate::session::Message;
use serde_json::Value;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use vcx_proto::{AttachRequest, Attachment, Client, Error, Lease};

/// A worker that moves to a new build closes its socket and opens it again within a few seconds.
const CONNECT_ATTEMPTS: u32 = 50;
const CONNECT_RETRY: Duration = if cfg!(test) { Duration::from_millis(2) } else { Duration::from_millis(200) };
const DISCONNECTED: &str = "The session runtime is disconnected.";
const RESTARTING: &str = "The session's worker is not running. Restarting it…";
const NOT_STARTED: &str = "The session's worker did not start. Pick a model to try again.";
/// Workers asked for in a row without one answering, before the window waits for the user to act.
const MAX_REVIVALS: u32 = 3;
/// Refusals a worker can lift by itself (a new build, a closed session): the window asks again at this pace.
const PASSING_REFUSALS: [&str; 2] = ["snapshotTooLarge", "busy"];
const REFUSED_RETRY: Duration = if cfg!(test) { Duration::from_millis(50) } else { Duration::from_secs(20) };

pub enum Command {
    Connect,
    /// Asks for a fresh snapshot on the connection already open.
    Attach,
    /// The owner started a worker again: connects to it, on the saved conversation `resume` when there is one.
    Revive { resume: Option<String> },
    Perform { action: &'static str, params: Value },
    /// Ends the session: the worker saves its conversation and closes it.
    End,
    Close,
}

pub fn spawn(socket: PathBuf, request: AttachRequest, session: Sender<Message>) -> (Sender<Command>, JoinHandle<()>) {
    let (sender, commands) = mpsc::channel();
    let link = Link { socket, request, session, client: None, lease: None, attempt: 0, refused: false, revivals: 0, reviving: false, waiting: Vec::new() };
    let thread = thread::Builder::new().name("vcx-link".into()).spawn(move || link.run(commands)).expect("a thread for the runtime link");
    (sender, thread)
}

struct Link {
    socket: PathBuf,
    request: AttachRequest,
    session: Sender<Message>,
    client: Option<Client>,
    lease: Option<Lease>,
    /// Numbers each connection, so the session can tell a dropped old connection from the one in use.
    attempt: u64,
    /// The last connect was refused for a reason that can pass, so it is tried again.
    refused: bool,
    revivals: u32,
    /// The owner was asked for a worker and has not answered yet.
    reviving: bool,
    /// What the user did with no worker to take it, performed once one is attached.
    waiting: Vec<(&'static str, Value)>,
}

impl Link {
    fn run(mut self, commands: Receiver<Command>) {
        loop {
            let command = match commands.recv_timeout(if self.refused { REFUSED_RETRY } else { Duration::MAX }) {
                Ok(command) => command,
                Err(RecvTimeoutError::Timeout) => Command::Connect,
                Err(RecvTimeoutError::Disconnected) => break,
            };
            match command {
                Command::Connect => self.connect(),
                Command::Attach => self.attach(),
                Command::Revive { resume } => self.revive(resume),
                Command::Perform { action, params } => self.perform(action, params),
                Command::End => self.end(),
                Command::Close => break,
            }
        }
        if let (Some(client), Some(lease)) = (&self.client, self.lease.take()) {
            let _ = lease.detach(client);
        }
    }

    fn tell(&self, message: Message) {
        let _ = self.session.send(message);
    }

    fn connect(&mut self) {
        let (mut failure, mut gone) = (Problem::default(), false);
        self.refused = false;
        for _ in 0..CONNECT_ATTEMPTS {
            self.attempt += 1;
            // Announced before the old connection is dropped, so its closing is not taken for the new one's.
            self.tell(Message::Connecting(self.attempt));
            self.lease = None;
            self.client = None;
            let asked = Instant::now();
            match self.open() {
                Ok(attachment) => return self.attached(attachment),
                // The worker answered and refused: asking again gets the same answer.
                Err(Error::Fault(fault)) => {
                    self.refused = PASSING_REFUSALS.contains(&fault.code.as_str());
                    (failure, gone) = (problem::failed(OPEN_SESSION, &Error::Fault(fault), asked.elapsed(), &Worker::Unasked), false);
                    break;
                }
                Err(error) => (failure, gone) = (problem::failed(OPEN_SESSION, &error, asked.elapsed(), &Worker::Unasked), no_worker(&error)),
            }
            thread::sleep(CONNECT_RETRY);
        }
        if gone {
            failure = if self.revivals < MAX_REVIVALS {
                Problem::new(RESTARTING, format!("It crashed or was ended. Start {} of {MAX_REVIVALS}.", self.revivals + 1))
            } else {
                Problem::new(NOT_STARTED, format!("{MAX_REVIVALS} starts in a row left nothing listening on {}: {}.", self.socket.display(), failure.title.trim_end_matches('.')))
            };
        }
        self.log(&failure);
        self.tell(Message::Attached(self.attempt, Err(failure)));
        if gone && self.revivals < MAX_REVIVALS {
            self.ask_for_worker();
        }
    }

    fn ask_for_worker(&mut self) {
        if !self.reviving {
            self.reviving = true;
            self.revivals += 1;
            self.tell(Message::WorkerGone);
        }
    }

    fn revive(&mut self, resume: Option<String>) {
        self.reviving = false;
        if self.lease.is_some() {
            return;
        }
        self.request.existing_only = false;
        if resume.is_some() {
            self.request.resume = resume;
        }
        self.connect();
    }

    fn open(&mut self) -> Result<Attachment, Error> {
        let (session, attempt) = (self.session.clone(), self.attempt);
        let client = Client::connect(&self.socket, move |event| drop(session.send(Message::Worker(attempt, event))))?;
        client.hello()?;
        let attachment = client.attach(&self.request)?;
        self.client = Some(client);
        Ok(attachment)
    }

    fn attach(&mut self) {
        let Some(client) = &self.client else { return self.tell(Message::Attached(self.attempt, Err(Problem::new(DISCONNECTED, format!("VCX was trying to {OPEN_SESSION}."))))) };
        let asked = Instant::now();
        match client.attach(&self.request) {
            Ok(attachment) => self.attached(attachment),
            Err(error) => {
                let problem = self.failed(OPEN_SESSION, &error, asked);
                self.tell(Message::Attached(self.attempt, Err(problem)));
            }
        }
    }

    fn attached(&mut self, attachment: Attachment) {
        self.lease = Some(Lease::of(&attachment));
        // The first prompt and the thread to resume belong to the first attach only.
        self.request.prompt.clear();
        self.request.resume = None;
        self.revivals = 0;
        self.tell(Message::Attached(self.attempt, Ok(attachment)));
        for (action, params) in std::mem::take(&mut self.waiting) {
            self.perform(action, params);
        }
    }

    fn perform(&mut self, action: &'static str, params: Value) {
        let (Some(client), Some(lease)) = (&self.client, &mut self.lease) else { return self.wait_for_worker(action, params) };
        let asked = Instant::now();
        match lease.perform(client, action, params) {
            Ok(answer) => {
                if let Some(query) = answer.get("commandQuery").and_then(Value::as_str) {
                    self.tell(Message::CommandQuery(query.to_owned()));
                }
            }
            // The connection closed under the request (a build swap): the reconnect that follows has its own card.
            Err(Error::Disconnected) => {}
            Err(error) => self.tell(Message::Notice(self.failed(problem::doing(action), &error, asked))),
        }
    }

    fn failed(&self, task: &str, error: &Error, asked: Instant) -> Problem {
        let waited = asked.elapsed();
        let worker = match (error, &self.client) {
            (Error::Timeout, Some(client)) => Worker::probe(client, &self.request.session_id),
            _ => Worker::Unasked,
        };
        let problem = problem::failed(task, error, waited, &worker);
        self.log(&problem);
        problem
    }

    fn log(&self, problem: &Problem) {
        problem::log(&self.socket, &self.request.session_id, problem);
    }

    /// Keeps the latest of each action: a draft saved at every key, or a model picked twice, goes once.
    fn wait_for_worker(&mut self, action: &'static str, params: Value) {
        self.waiting.retain(|(waiting, _)| *waiting != action);
        self.waiting.push((action, params));
        if !self.reviving {
            self.revivals = 0;
        }
        self.ask_for_worker();
    }

    /// Only the worker's refusal, or no answer, keeps the session: a worker that is gone has nothing left to save.
    fn end(&mut self) {
        let asked = Instant::now();
        let problem = match (&self.client, &mut self.lease) {
            (Some(client), Some(lease)) => match lease.perform(client, "close", Value::Object(Default::default())) {
                Err(error @ (Error::Fault(_) | Error::Timeout)) => Some(self.failed(problem::doing("close"), &error, asked)),
                _ => None,
            },
            _ => None,
        };
        self.tell(Message::Ended(problem));
    }
}

/// Nothing listens on the socket: no worker, rather than one slow to answer.
fn no_worker(error: &Error) -> bool {
    matches!(error, Error::Io(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;
    use std::path::Path;

    const WAIT: Duration = Duration::from_secs(10);
    /// The client connects only to a socket in a folder of the user's own, closed to others.
    const PRIVATE_FOLDER: u32 = 0o700;
    const PRIVATE_SOCKET: u32 = 0o600;

    /// A worker on its own socket that answers hello and attach, and the close with `close`.
    fn worker(name: &str, close: Value) -> PathBuf {
        serve(name, close, 0)
    }

    /// The same worker, refusing the first `refusals` attaches as too large, one connection each.
    fn serve(name: &str, close: Value, refusals: usize) -> PathBuf {
        let folder = PathBuf::from(format!("/tmp/vcx-link-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir(&folder).unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(PRIVATE_FOLDER)).unwrap();
        let socket = folder.join("worker.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(PRIVATE_SOCKET)).unwrap();
        thread::spawn(move || for connection in 0.. {
            let Ok((stream, _)) = listener.accept() else { return };
            let mut writer = stream.try_clone().unwrap();
            for line in BufReader::new(stream).lines() {
                let Ok(line) = line else { break };
                let request: Value = serde_json::from_str(&line).unwrap();
                let mut answer = match request["method"].as_str() {
                    Some("hello") => json!({"result": {"protocol": vcx_proto::client::PROTOCOL_VERSION}}),
                    Some("attach") if connection < refusals => json!({"error": {"code": "snapshotTooLarge", "message": "too large"}}),
                    Some("attach") => json!({"result": {"lease": "L", "revision": 1, "state": {}}}),
                    Some("perform") if request["params"]["action"] == "close" => close.clone(),
                    Some("perform") if request["params"]["action"] == "command" => json!({"result": {"commandQuery": "/model "}}),
                    _ => json!({"result": {}}),
                };
                answer["id"] = request["id"].clone();
                if writer.write_all(format!("{answer}\n").as_bytes()).is_err() {
                    break;
                }
            }
        });
        socket
    }

    fn ended(socket: &Path) -> Option<Problem> {
        let (session, messages) = mpsc::channel();
        let (link, _thread) = spawn(socket.to_owned(), AttachRequest { session_id: "S".into(), ..Default::default() }, session);
        link.send(Command::Connect).unwrap();
        link.send(Command::End).unwrap();
        let deadline = std::time::Instant::now() + WAIT;
        loop {
            match messages.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())) {
                Ok(Message::Ended(problem)) => {
                    let _ = std::fs::remove_dir_all(socket.parent().unwrap());
                    return problem;
                }
                Ok(_) => {}
                Err(error) => panic!("the link never said the session ended: {error}"),
            }
        }
    }

    #[test]
    fn keeps_the_session_when_the_worker_refuses_to_close_it_and_says_why() {
        let socket = worker("refused", json!({"error": {"code": "actionFailed", "message": "Could not save the current conversation."}}));

        let problem = ended(&socket);

        assert_eq!(problem, Some(Problem::new("Could not save the current conversation.", "VCX was trying to save and end this session.")));
    }

    #[test]
    fn hands_the_session_the_menu_a_command_answered() {
        let socket = worker("menu", json!({"result": {}}));
        let (session, messages) = mpsc::channel();
        let (link, _thread) = spawn(socket.clone(), AttachRequest { session_id: "S".into(), ..Default::default() }, session);
        link.send(Command::Connect).unwrap();

        link.send(Command::Perform { action: "command", params: json!({"text": "/model"}) }).unwrap();

        let query = messages.iter().find_map(|message| if let Message::CommandQuery(query) = message { Some(query) } else { None });
        let _ = std::fs::remove_dir_all(socket.parent().unwrap());
        assert_eq!(query.as_deref(), Some("/model "));
    }

    #[test]
    fn attaches_on_its_own_once_a_worker_that_refused_the_conversation_takes_it() {
        let socket = serve("too-large", json!({"result": {}}), 1);
        let (session, messages) = mpsc::channel();
        let (link, _thread) = spawn(socket.clone(), AttachRequest { session_id: "S".into(), ..Default::default() }, session);

        link.send(Command::Connect).unwrap();

        let attached: Vec<bool> = std::iter::from_fn(|| messages.recv_timeout(WAIT).ok())
            .filter_map(|message| if let Message::Attached(_, result) = message { Some(result.is_ok()) } else { None }).take(2).collect();
        let _ = std::fs::remove_dir_all(socket.parent().unwrap());
        assert_eq!(attached, [false, true]);
    }

    #[test]
    fn performs_a_command_given_with_no_worker_once_one_is_started_again() {
        let missing = PathBuf::from(format!("/tmp/vcx-link-{}-revived/worker.sock", std::process::id()));
        let (session, messages) = mpsc::channel();
        let (link, _thread) = spawn(missing, AttachRequest { session_id: "S".into(), existing_only: true, ..Default::default() }, session);
        link.send(Command::Connect).unwrap();
        let asked = messages.iter().any(|message| matches!(message, Message::WorkerGone));

        link.send(Command::Perform { action: "command", params: json!({"text": "/model claude"}) }).unwrap();
        let socket = worker("revived", json!({"result": {}}));
        link.send(Command::Revive { resume: None }).unwrap();

        let query = std::iter::from_fn(|| messages.recv_timeout(WAIT).ok()).find_map(|message| if let Message::CommandQuery(query) = message { Some(query) } else { None });
        let _ = std::fs::remove_dir_all(socket.parent().unwrap());
        assert!(asked);
        assert_eq!(query.as_deref(), Some("/model "));
    }

    #[test]
    fn stops_asking_for_a_worker_that_never_starts_until_the_user_acts() {
        let missing = PathBuf::from(format!("/tmp/vcx-link-{}-never/worker.sock", std::process::id()));
        let (session, messages) = mpsc::channel();
        let (link, _thread) = spawn(missing, AttachRequest { session_id: "S".into(), ..Default::default() }, session);
        link.send(Command::Connect).unwrap();
        let mut asked = 0;
        for message in messages.iter() {
            match message {
                Message::WorkerGone => {
                    asked += 1;
                    link.send(Command::Revive { resume: None }).unwrap();
                }
                Message::Attached(_, Err(problem)) if problem.title == NOT_STARTED => break,
                _ => {}
            }
        }

        link.send(Command::Perform { action: "command", params: json!({"text": "/model claude"}) }).unwrap();

        let asked_again = std::iter::from_fn(|| messages.recv_timeout(WAIT).ok()).any(|message| matches!(message, Message::WorkerGone));
        assert_eq!((asked, asked_again), (MAX_REVIVALS, true));
    }

    #[test]
    fn ends_the_session_once_the_worker_closed_it() {
        let socket = worker("closed", json!({"result": {}}));

        let problem = ended(&socket);

        assert_eq!(problem, None);
    }
}
