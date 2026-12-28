//! Reads aloud the answer band he clicks, with the voice his PC generates (`voice` in mr-linux-pc). One thread speaks for
//! every window, so a click anywhere replaces what is being said. It falls silent when a microphone starts listening
//! (dictation, a call). The page hears `speech {id}` once its band is over, whatever ended it.

mod microphone;
mod player;

use player::Player;
use serde_json::{Value, json};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;
use vcx_agents::http;
use vcx_shell::problem::Problem;

const VOICE: &str = "http://mr-msi:8092/say";
const PROXY: &str = "socks5h://127.0.0.1:1056";
/// The PC sends the first sound in about a second; past this, the rest is given up.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(20);
/// How soon a second click is noticed while the PC has not answered yet.
const HUSH_POLL: Duration = Duration::from_millis(50);
const FAILED: &str = "Could not read it aloud";

#[derive(Clone, Debug, PartialEq)]
struct Line {
    window: u64,
    /// The page's own number for this click.
    id: u64,
    text: String,
}

#[derive(Default)]
struct Shared {
    /// What he wants to hear; taken away, or replaced, to silence it.
    wanted: Mutex<Option<Line>>,
    news: Condvar,
}

impl Shared {
    fn wanted(&self) -> MutexGuard<'_, Option<Line>> {
        self.wanted.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn wants(&self, line: &Line) -> bool {
        self.wanted().as_ref() == Some(line)
    }

    fn next(&self) -> Line {
        let mut wanted = self.wanted();
        loop {
            if let Some(line) = &*wanted {
                return line.clone();
            }
            wanted = self.news.wait(wanted).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    fn over(&self, line: &Line) {
        self.wanted().take_if(|wanted| wanted == line);
    }
}

#[derive(Default)]
pub struct Speech {
    shared: Arc<Shared>,
}

impl Speech {
    /// `tell` hands a message to a window's page.
    pub fn start(tell: impl Fn(u64, Value) + Send + 'static) -> Self {
        let speech = Self::default();
        let shared = speech.shared.clone();
        thread::spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
            loop {
                let line = shared.next();
                let said = say(&runtime, &shared, &line);
                shared.over(&line);
                tell(line.window, json!({"type": "speech", "id": line.id}));
                if let Err(problem) = said {
                    tell(line.window, Problem::new(FAILED, problem).notice());
                }
            }
        });
        speech
    }

    pub fn say(&self, window: u64, id: u64, text: String) {
        *self.shared.wanted() = Some(Line { window, id, text });
        self.shared.news.notify_one();
    }

    /// Silences what this window asked for, never another window's.
    pub fn hush(&self, window: u64) {
        self.shared.wanted().take_if(|line| line.window == window);
    }
}

/// Says `line` whole, or until it is no longer wanted.
fn say(runtime: &tokio::runtime::Runtime, shared: &Shared, line: &Line) -> Result<(), String> {
    // A microphone already on when he clicked does not silence what he asked for.
    let in_call = microphone::listening();
    let wanted = || shared.wants(line) && (in_call || !microphone::listening());
    let mut player = None;
    let heard = runtime.block_on(async {
        let sound = fetch(VOICE, PROXY, &line.text, |sound| {
            if player.is_none() {
                player = Some(Player::open(player::FULL_VOLUME)?);
            }
            player.as_mut().map_or(Ok(()), |player| player.play(sound))
        });
        let hushed = async {
            while wanted() {
                tokio::time::sleep(HUSH_POLL).await;
            }
        };
        tokio::select! {
            heard = sound => heard,
            () = hushed => Ok(()),
        }
    });
    if let Some(player) = player {
        player.finish(wanted);
    }
    heard
}

/// Hands `play` the sound as it arrives, until it refuses some.
async fn fetch(url: &str, proxy: &str, text: &str, mut play: impl FnMut(&[u8]) -> Result<(), String>) -> Result<(), String> {
    let endpoint = http::endpoint(url)?;
    let proxy = http::proxy(proxy).map_err(|_| "The voice's proxy is not valid.")?;
    let body = json!({"text": text}).to_string();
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
    use std::time::Instant;

    fn wanted(speech: &Speech) -> Option<(u64, u64)> {
        speech.shared.wanted().as_ref().map(|line| (line.window, line.id))
    }

    #[test]
    fn a_click_replaces_what_is_said_and_only_its_own_window_silences_it() {
        let speech = Speech::default();

        speech.say(1, 1, "Ship it?".into());
        let first = speech.shared.next();
        speech.say(2, 1, "Merge it?".into());
        let replaced = !speech.shared.wants(&first);
        speech.shared.over(&first);
        speech.hush(1);
        let kept = wanted(&speech);
        speech.hush(2);

        assert_eq!((replaced, kept, wanted(&speech)), (true, Some((2, 1)), None));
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
