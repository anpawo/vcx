//! The made-up agents as the tests start them. Having a test here is also what makes `cargo test --workspace` build them.

use std::io::Write;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};
use vcx_testkit::{fake, installed_fake, sweep_dead_runs};

const WAIT: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(50);

#[test]
fn a_link_named_after_a_fake_runs_it_without_naming_it_again() {
    let folder = std::env::temp_dir().join(format!("vcx-fixture-{}", vcx_testkit::session_id()));
    std::fs::create_dir(&folder).unwrap();
    let asked = "{\"id\":1,\"method\":\"initialize\",\"params\":{}}\n";

    let named = said(&fake(&["codex"]), asked);
    let linked = said(&[installed_fake("codex", &folder).to_string_lossy().into_owned()], asked);

    std::fs::remove_dir_all(&folder).unwrap();
    assert!(named.contains("\"id\":1"), "{named}");
    assert_eq!(linked, named);
}

#[test]
fn a_sanitized_recording_names_no_one_and_gives_an_id_the_same_fake_each_time() {
    let folder = std::env::temp_dir().join(format!("vcx-sanitize-{}", vcx_testkit::session_id()));
    std::fs::create_dir(&folder).unwrap();
    let (raw, clean) = (folder.join("raw.jsonl"), folder.join("clean.jsonl"));
    let id = "0B9DDE4C-1B5F-4F6B-9C57-7C9E6D3C1A11";
    let message = serde_json::json!({"type": "assistant", "text": format!("{id} in {} by someone@mail.org", folder.display()), "again": id});
    std::fs::write(&raw, format!("{}\n", serde_json::json!({"t": 1, "dir": "recv", "message": message}))).unwrap();

    said(&fake(&["sanitize", "claude", raw.to_str().unwrap(), folder.to_str().unwrap(), clean.to_str().unwrap()]), "");

    let kept = std::fs::read_to_string(&clean).unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    let kept: serde_json::Value = serde_json::from_str(&kept).unwrap();
    assert_eq!(kept["message"]["again"], "00000000-0000-4000-8000-000000000001");
    assert_eq!(kept["message"]["text"], "00000000-0000-4000-8000-000000000001 in /tmp/vcx-fixture/project by user@example.com");
}

#[test]
fn a_records_agent_ends_when_its_worker_dies_before_reading_an_answer() {
    let folder = std::env::temp_dir().join(format!("vcx-records-{}", vcx_testkit::session_id()));
    std::fs::create_dir(&folder).unwrap();
    let command = fake(&["records"]);
    let mut agent = Command::new(&command[0]).args(&command[1..]).env("VCX_RUNTIME_HOME", folder.join("runtime"))
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();

    drop(agent.stdout.take());
    agent.stdin.take().unwrap().write_all(b"{\"id\":1,\"method\":\"initialize\",\"params\":{}}\n").unwrap();

    let ended = ending(agent);
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(ended.is_some(), "the agent outlived its worker");
}

#[test]
fn a_killed_run_has_its_processes_stopped_and_its_folder_removed_while_a_live_one_keeps_its_own() {
    let mut killed = Command::new("/usr/bin/true").spawn().unwrap();
    killed.wait().unwrap();
    let run = |owner: u32| {
        let folder = std::path::PathBuf::from(format!("/tmp/vcx-rust-{owner}-sweep"));
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("log"), "").unwrap();
        let process = Command::new("/usr/bin/tail").arg("-f").arg(folder.join("log")).stdout(Stdio::null()).spawn().unwrap();
        (folder, process)
    };
    let (dead, left) = run(killed.id());
    let (live, mut kept) = run(std::process::id());

    sweep_dead_runs();

    let (left, still) = (ending(left), kept.try_wait().unwrap());
    let folders = (dead.exists(), live.exists());
    let _ = kept.kill();
    let _ = kept.wait();
    let _ = std::fs::remove_dir_all(&live);
    assert!(left.is_some(), "the killed run's process still runs");
    assert!(still.is_none(), "the live run's process was stopped");
    assert_eq!(folders, (false, true));
}

/// How the process ended by itself within `WAIT`, if it did; it is gone either way.
fn ending(mut process: Child) -> Option<ExitStatus> {
    let deadline = Instant::now() + WAIT;
    let mut ended = process.try_wait().unwrap();
    while ended.is_none() && Instant::now() < deadline {
        std::thread::sleep(POLL);
        ended = process.try_wait().unwrap();
    }
    let _ = process.kill();
    let _ = process.wait();
    ended
}

fn said(command: &[String], input: &str) -> String {
    let mut child = Command::new(&command[0]).args(&command[1..]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
}
