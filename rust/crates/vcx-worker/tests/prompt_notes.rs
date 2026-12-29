//! What the worker adds to a prompt: no ERRORS rules for an agent whose own hooks hand them over (Qwen's, which has
//! none, are in `providers.rs`), and a warning on a low disk.

mod common;

use serde_json::Value;
use std::path::Path;
use vcx_conformance::Target;
use vcx_conformance::peer::{Held, answered, user_rows};
use vcx_model::SessionState;
use vcx_testkit::{RUNTIME, RustWorker};

/// The input the agent echoed for the prompt holding `words`.
fn echoed_input(state: &SessionState, words: &str) -> String {
    let answers = state.items.values().filter(|item| item["type"] == "agentMessage");
    let mut inputs = answers.map(|answer| serde_json::from_str::<Value>(answer["text"].as_str().unwrap()).unwrap()["input"].as_str().unwrap().to_owned());
    inputs.find(|input| input.contains(words)).expect("an answer")
}

#[test]
fn adds_no_rules_for_an_agent_whose_own_hooks_run_gateguard() {
    let worker = RustWorker::start_with_history(Path::new(env!("CARGO_BIN_EXE_vcx-worker")), "hooked-agent");
    common::gateguard(&worker.directory.join(RUNTIME), "Build one project at a time.");
    let mut held = Held::open(&Target { socket: worker.socket.clone(), directory: worker.directory.clone(), pid: worker.pid() });

    held.turn("build one project at a time fixture:echo");

    assert!(!echoed_input(held.replica.state().unwrap(), "build one project").contains("VCX note"));
}

#[test]
fn warns_the_agent_of_each_turn_started_on_a_low_disk() {
    let worker = RustWorker::start_with_history(Path::new(env!("CARGO_BIN_EXE_vcx-worker")), "low-disk");
    let free = worker.directory.join(RUNTIME).join(vcx_worker::disk::TEST_FREE);
    let mut held = Held::open(&Target { socket: worker.socket.clone(), directory: worker.directory.clone(), pid: worker.pid() });

    std::fs::write(&free, "6200000000").unwrap();
    held.turn("fixture:echo low");
    let low = echoed_input(held.replica.state().unwrap(), "echo low");
    std::fs::write(&free, "40000000000").unwrap();
    held.turn("fixture:echo room");
    held.follow(|state| user_rows(state) == 2 && answered(state));
    let room = echoed_input(held.replica.state().unwrap(), "echo room");

    assert!(low.contains("Low disk: 6.2 GB free, under 20 GB."), "{low}");
    assert!(!room.contains("Low disk"), "{room}");
}
