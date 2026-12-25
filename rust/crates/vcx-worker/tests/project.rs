//! The session stands where its agent's lone `cd` or a frontend puts it, and an agent in no project is told with each
//! prompt to pick one. The fixture agent stands in for every agent.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use vcx_conformance::Target;
use vcx_conformance::peer::{Held, Peer, answered, prompt, request_for, user_rows};
use vcx_model::SessionState;
use vcx_proto::AttachRequest;
use vcx_testkit::RustWorker;

const UNFILED: &str = "This chat is in no project folder yet.";

fn target(worker: &RustWorker) -> Target {
    Target { socket: worker.socket.clone(), directory: worker.directory.clone(), pid: worker.pid() }
}

fn meta<'a>(state: &'a SessionState, key: &str) -> &'a Value {
    state.meta.get(key).unwrap_or(&Value::Null)
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

fn start(name: &str) -> RustWorker {
    RustWorker::start(Path::new(env!("CARGO_BIN_EXE_vcx-worker")), name)
}

/// A worker whose home is its own `home` folder, so `~` and `~/self` are the test's.
fn with_home(name: &str) -> RustWorker {
    RustWorker::start_provider(Path::new(env!("CARGO_BIN_EXE_vcx-worker")), name, "codex", &vcx_testkit::fake(&["codex"]), &json!({}))
}

fn open_in(worker: &RustWorker, cwd: &Path) -> Held {
    let target = target(worker);
    let request = AttachRequest { cwd: text(cwd).to_owned(), ..request_for(&target, &vcx_testkit::session_id()) };
    let mut held = Held::attach(Peer::greeted(&target), &request);
    held.follow(|state| meta(state, "ready") == &json!(true));
    held
}

/// Sends the prompt and follows the session until its `prompts`-th turn is answered.
fn turn(held: &mut Held, text: &str, prompts: usize) {
    held.lease.perform(&held.peer.client, "send", prompt(text)).expect("the worker takes the prompt");
    held.follow(|state| user_rows(state) == prompts && answered(state));
}

/// What the fixture echoed of the turn `fixture:echo` started: its `cwd` and its whole input.
fn echoed(state: &SessionState) -> Vec<Value> {
    let answers = state.items.values().filter(|item| item.get("type") == Some(&json!("agentMessage")));
    answers.filter_map(|item| serde_json::from_str::<Value>(item.get("text")?.as_str()?).ok()).filter(|echo| echo.get("input").is_some()).collect()
}

fn folder(path: PathBuf) -> PathBuf {
    std::fs::create_dir_all(&path).unwrap();
    path
}

#[test]
fn a_lone_cd_moves_the_session_at_any_prompt() {
    let worker = start("project-cd");
    let (atlas, other) = (folder(worker.directory.join("atlas")), folder(worker.directory.join("other")));
    let mut held = open_in(&worker, &worker.directory);

    turn(&mut held, &format!("fixture:cd:{}", text(&atlas)), 1);
    let moved = meta(held.replica.state().unwrap(), "cwd").clone();
    turn(&mut held, &format!("fixture:cd:{}", text(&other)), 2);

    let state = held.replica.state().unwrap();
    assert_eq!(moved, json!(text(&atlas)));
    assert_eq!(meta(state, "cwd"), text(&other));
    assert_eq!(meta(state, "conversationDirectory"), text(&worker.directory));
}

#[test]
fn a_turn_that_edits_files_in_another_project_leaves_the_session_where_it_is() {
    let worker = start("project-turn");
    let atlas = folder(worker.directory.join("atlas/.git"));
    let mut held = open_in(&worker, &worker.directory);

    turn(&mut held, &format!("fixture:edit:{}/notes/todo.md", text(atlas.parent().unwrap())), 1);

    assert_eq!(meta(held.replica.state().unwrap(), "cwd"), text(&worker.directory));
}

#[test]
fn a_frontend_moves_the_session_to_an_existing_folder_only() {
    let worker = start("project-move");
    let atlas = folder(worker.directory.join("atlas"));
    let mut held = open_in(&worker, &worker.directory);

    let moved = held.lease.perform(&held.peer.client, "moveDirectory", json!({"path": format!("{}/../atlas/", text(&atlas))}));
    let missing = held.lease.perform(&held.peer.client, "moveDirectory", json!({"path": format!("{}/missing", text(&atlas))}));

    held.follow(|state| meta(state, "cwd") == text(&atlas));
    assert!(moved.is_ok());
    assert!(missing.is_err_and(|error| error.to_string().contains("Directory does not exist: ")));
}

#[test]
fn an_agent_in_no_project_is_told_to_pick_one_until_its_cd_does() {
    let worker = with_home("project-unfiled");
    let home = worker.directory.join("home");
    let atlas = folder(home.join("self/atlas"));
    let mut held = open_in(&worker, &home);

    turn(&mut held, "fixture:echo fix atlas", 1);
    turn(&mut held, &format!("fixture:cd:{}", text(&atlas)), 2);
    turn(&mut held, "fixture:echo and again", 3);

    let state = held.replica.state().unwrap();
    let echo = echoed(state);
    let told = |words: &str| echo.iter().find(|echo| echo["input"].as_str().unwrap().contains(words)).unwrap()["input"].as_str().unwrap().contains(UNFILED);
    assert_eq!(meta(state, "cwd"), text(&atlas));
    assert_eq!((told("fix atlas"), told("and again")), (true, false));
}
