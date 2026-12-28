//! `vcx --take-phone`: a session `claude remote-control` started for his phone moves into a VCX window. The server
//! starts each session as a claude of its own that no window can read, so that claude is frozen and the window's own
//! goes on in the same conversation and the same phone session. Frozen, not killed: with its claude gone, the server
//! starts another at the next message after a minute's quiet, which takes the phone from the window. What he had just
//! sent goes with it: Remote Control counts a prompt the frozen claude had begun as done once the next one connects,
//! and nobody answers it (28/12/2026).

use crate::{Context, Open, launcher};
use serde_json::Value;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use vcx_config::{Provider, phone};

/// Set to `bridge` in the hooks of a session the server started, and in no other.
const KIND_VARIABLE: &str = "CLAUDE_CODE_ENVIRONMENT_KIND";
const PID_VARIABLE: &str = "CLAUDE_PID";
/// The prompt the hook hands to the process that takes the session.
const PROMPT_VARIABLE: &str = "VCX_PHONE_PROMPT";
/// What only a claude started by the server has among its arguments.
const SERVED: &str = "--sdk-url";

#[derive(Debug, PartialEq)]
struct Served {
    session: String,
    remote: String,
    cwd: String,
}

/// The `UserPromptSubmit` hook of the phone server's sessions. It holds the prompt while a process of its own, which
/// outlives claude, takes the session; when that one fails, the prompt goes on where it was.
pub fn hook() -> Result<(), String> {
    if std::env::var(KIND_VARIABLE).as_deref() != Ok("bridge") {
        return Ok(());
    }
    let pid = std::env::var(PID_VARIABLE).map_err(|_| "This hook runs in no Claude session.")?;
    let prompt = std::io::read_to_string(std::io::stdin()).map(|input| prompt(&input)).unwrap_or_default();
    // Under the name `vcx`, which is what asks `open` for the window.
    let program = std::env::args_os().next().unwrap_or_else(|| "vcx".into());
    let mut taker = Command::new(program).args(["--take-phone", &pid]).env(PROMPT_VARIABLE, prompt).process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::inherit())
        .spawn().map_err(|error| format!("Cannot take the phone session: {error}."))?;
    taker.wait().map(drop).map_err(|error| error.to_string())
}

/// Freezes the server's claude `pid` and becomes `open` on a window that goes on with its conversation, unless one
/// already does: Remote Control gave that one the prompt too.
pub fn take(context: &Context, pid: i32) -> Result<(), String> {
    if !arguments(pid).is_some_and(|arguments| is_served(&arguments)) {
        return Err(format!("{pid} is no session of the phone server."));
    }
    let served = registered(&context.home, pid)?;
    phone::remember(&context.homes.worker_state(), &served.session, &served.remote, pid)?;
    let shown = shown(&context.home, &served.session, pid);
    signal(pid, "-STOP")?;
    // A frozen claude no longer runs the conversation, whatever reads the registry.
    let _ = std::fs::remove_file(registry(&context.home, pid));
    if shown {
        return Ok(());
    }
    let cwd = served.cwd.clone();
    let prompt = std::env::var(PROMPT_VARIABLE).unwrap_or_default();
    let problem = launcher::open_window(Some(Open { cwd: served.cwd, prompt, resume: Some(Provider::Claude.native_thread(&served.session)), ..Open::default() }), Path::new(&cwd));
    signal(pid, "-CONT")?;
    Err(problem)
}

fn registry(home: &Path, pid: i32) -> PathBuf {
    home.join(format!(".claude/sessions/{pid}.json"))
}

/// The command line of a running process.
fn arguments(pid: i32) -> Option<String> {
    let listed = Command::new("/bin/ps").args(["-ww", "-o", "args=", "-p", &pid.to_string()]).output().ok()?;
    Some(String::from_utf8_lossy(&listed.stdout).trim().to_owned()).filter(|arguments| !arguments.is_empty())
}

fn is_served(arguments: &str) -> bool {
    arguments.split_whitespace().any(|word| word == SERVED)
}

/// Whether a claude other than the server's already runs `session`.
fn shown(home: &Path, session: &str, served: i32) -> bool {
    let entries = std::fs::read_dir(home.join(".claude/sessions")).into_iter().flatten().flatten();
    entries.filter_map(|entry| entry.path().file_stem()?.to_str()?.parse::<i32>().ok())
        .filter(|pid| *pid != served && registered(home, *pid).is_ok_and(|entry| entry.session == session))
        .any(|pid| arguments(pid).is_some_and(|arguments| !is_served(&arguments)))
}

/// What he sent, in the hook's input.
fn prompt(input: &str) -> String {
    serde_json::from_str::<Value>(input).ok().and_then(|input| input["prompt"].as_str().map(str::to_owned)).unwrap_or_default()
}

/// Claude's own registry of its running sessions.
fn registered(home: &Path, pid: i32) -> Result<Served, String> {
    let entry: Value = std::fs::read(registry(home, pid)).ok().and_then(|data| serde_json::from_slice(&data).ok()).ok_or_else(|| format!("Claude session {pid} is not registered."))?;
    let field = |key: &str| entry[key].as_str().filter(|value| !value.is_empty()).map(str::to_owned).ok_or_else(|| format!("Claude session {pid} has no {key}."));
    Ok(Served { session: field("sessionId")?, remote: field("bridgeSessionId")?, cwd: field("cwd")? })
}

fn signal(pid: i32, name: &str) -> Result<(), String> {
    let sent = Command::new("/bin/kill").args([name, &pid.to_string()]).stderr(Stdio::null()).status().is_ok_and(|status| status.success());
    if sent { Ok(()) } else { Err(format!("Claude session {pid} is gone.")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hands_over_the_prompt_the_hook_was_given() {
        let read = [r#"{"hook_event_name":"UserPromptSubmit","prompt":"line one\nline two"}"#, "{}", ""].map(prompt);

        assert_eq!(read, ["line one\nline two", "", ""]);
    }

    #[test]
    fn reads_the_conversation_and_its_phone_session_from_claudes_registry() {
        let home = std::env::temp_dir().join(format!("vcx-served-{}", std::process::id()));
        std::fs::create_dir_all(home.join(".claude/sessions")).unwrap();
        std::fs::write(home.join(".claude/sessions/7.json"), r#"{"sessionId":"S","bridgeSessionId":"session_1","cwd":"/work"}"#).unwrap();
        std::fs::write(home.join(".claude/sessions/8.json"), r#"{"sessionId":"S","cwd":"/work"}"#).unwrap();

        let read = [7, 8, 9].map(|pid| registered(&home, pid).ok());

        std::fs::remove_dir_all(&home).unwrap();
        assert_eq!(read, [Some(Served { session: "S".into(), remote: "session_1".into(), cwd: "/work".into() }), None, None]);
    }

    #[test]
    fn leaves_a_process_the_phone_server_did_not_start_running() {
        let home = std::env::temp_dir();
        let context = Context { homes: vcx_config::Homes::under(&home), threads: Vec::new(), home };
        let mut other = Command::new("/bin/sleep").arg("30").spawn().unwrap();

        let refused = take(&context, other.id() as i32);

        let running = other.try_wait().unwrap().is_none();
        other.kill().unwrap();
        other.wait().unwrap();
        assert!(refused.is_err() && running);
    }
}
