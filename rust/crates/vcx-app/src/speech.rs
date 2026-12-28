//! Reads aloud the question a reply ends on, with the voice his PC generates (`voice` in mr-linux-pc). One thread speaks for
//! every window, so two sessions never talk over each other. It waits while a microphone listens (dictation, a call) and
//! falls silent when one starts. With the PC off, or its card taken by a job, nothing is said.

mod microphone;
mod player;

use crate::idle;
use player::Player;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};
use vcx_agents::http;

const VOICE: &str = "http://mr-msi:8092/say";
const PROXY: &str = "socks5h://127.0.0.1:1056";
/// A question older than this, kept waiting by a call or by the others, is no longer said.
const STALE_AFTER: Duration = Duration::from_secs(5 * 60);
/// Away from the Mac this long, he may be asleep.
const AWAY_AFTER: Duration = Duration::from_secs(30 * 60);
const MICROPHONE_POLL: Duration = Duration::from_millis(500);
/// The PC sends the first sound in under a second; past this, the rest is given up.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(20);

/// A window's latest reply, as `follow` compares it with the one before.
pub struct Reply<'a> {
    pub session: &'a str,
    pub finished: bool,
    pub question: Option<&'a str>,
    /// The task to name first, for a window he is not looking at.
    pub from: Option<String>,
}

struct Line {
    session: String,
    text: String,
    since: Instant,
}

#[derive(Default)]
struct Queue {
    lines: VecDeque<Line>,
    /// The session being read aloud; taken away to silence it.
    speaking: Option<String>,
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    news: Condvar,
}

impl Shared {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

pub struct Speech {
    on: bool,
    /// Whether each session's last reply was finished when last seen.
    seen: HashMap<String, bool>,
    shared: Arc<Shared>,
}

impl Speech {
    pub fn start(on: bool) -> Self {
        let speech = Self::silent(on);
        let shared = speech.shared.clone();
        thread::spawn(move || speak_in_turn(&shared));
        speech
    }

    fn silent(on: bool) -> Self {
        Self { on, seen: HashMap::new(), shared: Arc::default() }
    }

    pub fn on(&self) -> bool {
        self.on
    }

    pub fn turn(&mut self, on: bool) {
        self.on = on;
        if !on {
            *self.shared.queue() = Queue::default();
        }
    }

    /// Says the question of each reply that just finished. One already there when its window opened (a launch, an update)
    /// is no news, and a session he has answered, or whose window is gone, falls silent.
    pub fn follow<'a>(&mut self, replies: impl IntoIterator<Item = Reply<'a>>) {
        let mut seen = HashMap::new();
        let mut queue = self.shared.queue();
        for reply in replies {
            let was = self.seen.get(reply.session).copied();
            seen.insert(reply.session.to_owned(), reply.finished);
            if !reply.finished {
                queue.silence(reply.session);
            } else if was == Some(false) && self.on && let Some(question) = reply.question {
                let text = reply.from.filter(|from| !from.is_empty()).map_or_else(|| question.to_owned(), |from| format!("{from} : {question}"));
                queue.lines.push_back(Line { session: reply.session.to_owned(), text, since: Instant::now() });
                self.shared.news.notify_one();
            }
        }
        for gone in self.seen.keys().filter(|session| !seen.contains_key(*session)) {
            queue.silence(gone);
        }
        drop(queue);
        self.seen = seen;
    }
}

impl Queue {
    fn silence(&mut self, session: &str) {
        self.lines.retain(|line| line.session != session);
        if self.speaking.as_deref() == Some(session) {
            self.speaking = None;
        }
    }
}

fn speak_in_turn(shared: &Shared) {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
    loop {
        let line = next(shared, microphone::listening);
        if idle::since_last_input() > AWAY_AFTER {
            continue;
        }
        let wanted = || shared.queue().speaking.is_some() && !microphone::listening();
        let mut player = None;
        let heard = runtime.block_on(fetch(VOICE, PROXY, &line.text, |sound| {
            if player.is_none() {
                player = Some(Player::open(player::FULL_VOLUME)?);
            }
            match &mut player {
                Some(player) if wanted() => player.play(sound),
                _ => Err(String::new()),
            }
        }));
        if let Some(player) = player {
            player.finish(wanted);
        }
        shared.queue().speaking = None;
        if let Err(problem) = heard && !problem.is_empty() {
            eprintln!("vcx-rust: not read aloud: {problem}");
        }
    }
}

/// Waits for a line to say, and for the microphone to be free.
fn next(shared: &Shared, listening: impl Fn() -> bool) -> Line {
    let mut queue = shared.queue();
    loop {
        queue.lines.retain(|line| line.since.elapsed() < STALE_AFTER);
        if queue.lines.is_empty() {
            queue = shared.news.wait(queue).unwrap_or_else(std::sync::PoisonError::into_inner);
        } else if listening() {
            queue = shared.news.wait_timeout(queue, MICROPHONE_POLL).unwrap_or_else(std::sync::PoisonError::into_inner).0;
        } else if let Some(line) = queue.lines.pop_front() {
            queue.speaking = Some(line.session.clone());
            return line;
        }
    }
}

/// Hands `play` the sound as it arrives, until it refuses some.
async fn fetch(url: &str, proxy: &str, text: &str, mut play: impl FnMut(&[u8]) -> Result<(), String>) -> Result<(), String> {
    let endpoint = http::endpoint(url)?;
    let proxy = http::proxy(proxy).map_err(|_| "The voice's proxy is not valid.")?;
    let body = serde_json::json!({"text": text}).to_string();
    let late = |_| "The PC's voice did not answer.".to_owned();
    let mut answer = tokio::time::timeout(ANSWER_TIMEOUT, http::post_json(&endpoint, proxy.as_ref(), body.as_bytes())).await.map_err(late)?.map_err(|error| error.to_string())?;
    if answer.status != 200 {
        return Err(format!("the PC's voice answered {}.", answer.status));
    }
    while let Some(sound) = tokio::time::timeout(ANSWER_TIMEOUT, answer.piece()).await.map_err(late)?.map_err(|error| error.to_string())? {
        play(&sound)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn reply(finished: bool, question: Option<&str>) -> Reply<'_> {
        Reply { session: "A", finished, question, from: None }
    }

    fn waiting(speech: &Speech) -> Vec<String> {
        speech.shared.queue().lines.iter().map(|line| line.text.clone()).collect()
    }

    #[test]
    fn says_a_question_once_when_its_reply_finishes_and_never_one_already_there() {
        let mut speech = Speech::silent(true);

        speech.follow([reply(true, Some("Old?"))]);
        let at_opening = waiting(&speech);
        speech.follow([reply(false, None)]);
        speech.follow([reply(true, Some("Ship it?"))]);
        speech.follow([reply(true, Some("Ship it?"))]);

        assert_eq!((at_opening, waiting(&speech)), (Vec::new(), vec!["Ship it?".to_owned()]));
    }

    #[test]
    fn names_the_task_of_a_window_he_is_not_in() {
        let mut speech = Speech::silent(true);

        speech.follow([reply(false, None)]);
        speech.follow([Reply { from: Some("Fix login".into()), ..reply(true, Some("Je push ?")) }]);

        assert_eq!(waiting(&speech), ["Fix login : Je push ?"]);
    }

    #[test]
    fn falls_silent_once_he_answers_closes_the_window_or_turns_it_off() {
        let asked = || {
            let mut speech = Speech::silent(true);
            speech.follow([reply(false, None)]);
            speech.follow([reply(true, Some("Ship it?"))]);
            speech.shared.queue().speaking = Some("A".into());
            speech
        };
        let (mut answered, mut closed, mut off) = (asked(), asked(), asked());

        answered.follow([reply(false, None)]);
        closed.follow([]);
        off.turn(false);

        for speech in [answered, closed, off] {
            assert!(waiting(&speech).is_empty() && speech.shared.queue().speaking.is_none());
        }
    }

    #[test]
    fn waits_for_the_microphone_to_be_free() {
        let mut speech = Speech::silent(true);
        speech.follow([reply(false, None)]);
        speech.follow([reply(true, Some("Ship it?"))]);
        let polls = std::cell::Cell::new(0);

        let line = next(&speech.shared, || { polls.set(polls.get() + 1); polls.get() < 3 });

        assert_eq!((line.text.as_str(), polls.get()), ("Ship it?", 3));
    }

    #[test]
    fn plays_the_sound_as_it_comes_and_says_when_the_voice_is_away() {
        let served = |answer: &'static [u8]| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/say", listener.local_addr().unwrap());
            thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut asked = Vec::new();
                while !asked.ends_with(b"}") {
                    let mut piece = [0; 4096];
                    let read = stream.read(&mut piece).unwrap();
                    asked.extend_from_slice(&piece[..read]);
                }
                stream.write_all(answer).unwrap();
            });
            let mut heard = Vec::new();
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            let end = runtime.block_on(fetch(&url, "", "Bonjour", |sound| { heard.extend_from_slice(sound); Ok(()) }));
            (heard, end)
        };

        let (sound, spoken) = served(b"HTTP/1.0 200 OK\r\n\r\nPCM bytes");
        let (nothing, away) = served(b"HTTP/1.0 503 Busy\r\nContent-Length: 2\r\n\r\n{}");

        assert_eq!((sound.as_slice(), spoken), (&b"PCM bytes"[..], Ok(())));
        assert_eq!((nothing, away), (Vec::new(), Err("the PC's voice answered 503.".to_owned())));
    }

    #[test]
    #[ignore = "asks his PC for a sentence, played at volume 0"]
    fn hears_a_sentence_from_the_pc() {
        let mut player = Player::open(0.0).unwrap();
        let (asked, mut first, mut bytes) = (Instant::now(), None, 0);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();

        let end = runtime.block_on(fetch(VOICE, PROXY, "Je lance le training sur le MSI ?", |sound| {
            first.get_or_insert_with(|| asked.elapsed());
            bytes += sound.len();
            player.play(sound)
        }));
        player.finish(|| true);

        println!("first sound after {first:?}, {bytes} bytes, heard whole after {:?}", asked.elapsed());
        assert_eq!(end, Ok(()));
        assert!(bytes > 24_000, "{bytes}");
    }
}
