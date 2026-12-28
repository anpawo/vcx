//! Live dictation: `vcx-dictation`, a program beside this one (`dictation/`), listens and writes what it hears, one JSON
//! object a line. It runs only while he dictates, so the microphone and the model's memory go with it.
//!
//! The page posts `dictateStart`, `dictateCut` (forget what was heard: he edited those words) and `dictateStop`; it hears
//! back `dictation {state: loading | listening | done}`, `{settled, live}` after each pass, or `{error}`.

use crate::problem::Problem;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, Weak};
use std::thread;

pub const PROGRAM: &str = "vcx-dictation";
/// A 16 kHz mono WAV heard in place of the microphone, the only thing a check may listen to.
const RECORDING: &str = "VCX_DICTATION_RECORDING";
const FAILED: &str = "Dictation stopped";

type Orders = Mutex<Option<ChildStdin>>;

/// A page's dictation. Dropped with its pane, it closes the program's input, which ends the program.
#[derive(Default)]
pub struct Dictation {
    orders: Arc<Orders>,
}

/// The one listening now: another window that starts ends it, or both would write the same words.
static LISTENING: Mutex<Weak<Orders>> = Mutex::new(Weak::new());

impl Dictation {
    pub fn handle(&mut self, message: &Value, quiet: bool, emit: impl Fn(Value) + Send + 'static) {
        match message["type"].as_str() {
            Some("dictateStart") => {
                let recording = std::env::var_os(RECORDING);
                if quiet && recording.is_none() {
                    return;
                }
                let started = program().and_then(|program| self.start(Command::new(program).args(recording)));
                match started {
                    Ok(output) => drop(thread::spawn(move || relay(output, emit))),
                    Err(problem) => fail(&problem, &emit),
                }
            }
            Some("dictateCut") => self.order("cut"),
            Some("dictateStop") => self.order("stop"),
            _ => {}
        }
    }

    fn start(&mut self, command: &mut Command) -> Result<impl BufRead + Send + use<>, String> {
        if let Some(other) = LISTENING.lock().unwrap().upgrade() {
            other.lock().unwrap().take();
        }
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|error| format!("{PROGRAM} did not start: {error}."))?;
        self.orders = Arc::new(Mutex::new(child.stdin.take()));
        *LISTENING.lock().unwrap() = Arc::downgrade(&self.orders);
        let output = child.stdout.take().ok_or("The dictation has no output.")?;
        thread::spawn(move || child.wait());
        Ok(BufReader::new(output))
    }

    fn order(&self, order: &str) {
        if let Some(input) = self.orders.lock().unwrap().as_mut() {
            // A program that has ended already has said so to the page.
            let _ = writeln!(input, "{order}");
        }
    }
}

fn program() -> Result<PathBuf, String> {
    let program = std::env::current_exe().map_err(|error| error.to_string())?.with_file_name(PROGRAM);
    if program.is_file() { Ok(program) } else { Err(format!("{} is missing: install VCX again.", program.display())) }
}

/// Hands the page each line, and an end when the program leaves without one.
fn relay(output: impl BufRead, emit: impl Fn(Value)) {
    for line in output.lines().map_while(Result::ok) {
        let Ok(mut message) = serde_json::from_str::<Value>(&line) else { continue };
        if let Some(problem) = message["error"].as_str() {
            return fail(problem, &emit);
        }
        let done = message["state"] == "done";
        message["type"] = json!("dictation");
        emit(message);
        if done {
            return;
        }
    }
    fail("The dictation program ended on its own.", &emit);
}

fn fail(problem: &str, emit: &impl Fn(Value)) {
    emit(json!({"type": "dictation", "error": problem}));
    emit(Problem::new(FAILED, problem).notice());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn relayed(lines: &str) -> Vec<Value> {
        let heard = Mutex::new(Vec::new());
        relay(lines.as_bytes(), |message| heard.lock().unwrap().push(message));
        heard.into_inner().unwrap()
    }

    #[test]
    fn hands_each_pass_to_the_page_up_to_the_end() {
        let heard = relayed("{\"settled\":\"\",\"live\":\"Fais un push\"}\nnot json\n{\"state\":\"done\"}\n");

        assert_eq!(heard, [json!({"type": "dictation", "settled": "", "live": "Fais un push"}), json!({"type": "dictation", "state": "done"})]);
    }

    #[test]
    fn tells_the_page_and_shows_a_notice_when_the_program_fails_or_leaves() {
        let (refused, left) = (relayed("{\"error\":\"No microphone.\"}\n"), relayed("{\"state\":\"listening\"}\n"));

        assert_eq!(refused, [json!({"type": "dictation", "error": "No microphone."}), json!({"type": "notice", "text": FAILED, "detail": "No microphone."})]);
        assert_eq!((left[1]["type"].as_str(), left[1]["error"].is_string(), left[2]["type"].as_str()), (Some("dictation"), true, Some("notice")));
    }

    #[test]
    fn ends_the_dictation_of_another_window_that_starts_listening() {
        let (mut first, mut second) = (Dictation::default(), Dictation::default());
        let (ended, end) = mpsc::channel();
        let output = first.start(&mut Command::new("/bin/cat")).unwrap();
        thread::spawn(move || ended.send(output.lines().map_while(Result::ok).collect::<Vec<_>>()));
        first.order("cut");

        let _listening = second.start(&mut Command::new("/bin/cat")).unwrap();

        assert_eq!(end.recv().unwrap(), ["cut"]);
    }
}
