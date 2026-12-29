//! A todo of the project's `TODO.md` and the Session task that names it finish together, whichever is marked first.
//! The fixture agent answers with the prompt it was sent, its session-tasks block included.

use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use vcx_conformance::Target;
use vcx_conformance::peer::{Held, Peer, answered, prompt, request_for, user_rows};
use vcx_model::{SessionState, view};
use vcx_proto::AttachRequest;
use vcx_testkit::RustWorker;
use vcx_worker::archive::TEST_FLAG;

/// A worker whose home is its own, a session in its project `~/self/atlas`, and that project's folder.
fn in_project(name: &str, todo: &str) -> (RustWorker, Held, PathBuf) {
    let worker = RustWorker::start_provider(Path::new(env!("CARGO_BIN_EXE_vcx-worker")), name, "claude", &vcx_testkit::fake(&["claude"]), &json!({}));
    fs::create_dir_all(worker.directory.join("runtime")).unwrap();
    fs::write(worker.directory.join("runtime").join(TEST_FLAG), "").unwrap();
    let folder = worker.directory.join("home/self/atlas");
    fs::create_dir_all(folder.join(".git")).unwrap();
    fs::write(folder.join("TODO.md"), todo).unwrap();
    let target = Target { socket: worker.socket.clone(), directory: worker.directory.clone(), pid: worker.pid() };
    let request = AttachRequest { cwd: folder.to_str().unwrap().to_owned(), ..request_for(&target, &vcx_testkit::session_id()) };
    let mut held = Held::attach(Peer::greeted(&target), &request);
    held.follow(|state| state.meta.get("ready") == Some(&json!(true)));
    (worker, held, folder)
}

fn turn(held: &mut Held, tasks: &Value, prompts: usize) {
    let text = format!("Plan\n\n```session-tasks\n{tasks}\n```");
    held.lease.perform(&held.peer.client, "send", prompt(&text)).expect("the worker takes the prompt");
    held.follow(|state| user_rows(state) == prompts && answered(state));
}

/// What the files under `folder` hold, one after the other.
fn contents(folder: &Path) -> String {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    entries.map(|path| if path.is_dir() { contents(&path) } else { fs::read_to_string(&path).unwrap_or_default() }).collect()
}

/// Each task's status as the page gets it.
fn status(state: &SessionState, task: &str) -> Value {
    let page = view::full(state);
    let items: Vec<&Value> = page["rows"].as_array().unwrap().iter().flat_map(|row| row["items"].as_array().unwrap()).collect();
    let tasks = items.iter().filter_map(|item| item["sessionTasks"].as_array()).flatten();
    tasks.filter(|shown| shown["id"] == task).last().map_or(Value::Null, |shown| shown["status"].clone())
}

#[test]
fn a_done_task_moves_its_todo_and_a_ticked_todo_marks_its_task_done() {
    let (worker, mut held, folder) = in_project("todos-both", "# Atlas\n\n- [ ] Write the export page: as CSV\n  with its header\n- [ ] Fix the login form\n- [ ] Unrelated\n");
    let (todo, done) = (folder.join("TODO.md"), folder.join("DONE.md"));
    turn(&mut held, &json!([
        {"id": "export", "title": "Write export", "status": "done", "todo": "Write the export page"},
        {"id": "login", "title": "Fix login", "status": "todo", "todo": "Fix the login form"}]), 1);

    assert_eq!(fs::read_to_string(&todo).unwrap(), "# Atlas\n\n- [ ] Fix the login form\n- [ ] Unrelated\n");
    assert!(fs::read_to_string(&done).unwrap().ends_with("\n\n- [x] Write the export page: as CSV\n  with its header\n"));
    assert_eq!(status(held.replica.state().unwrap(), "login"), "todo");

    fs::write(&todo, "# Atlas\n\n- [x] Fix the login form\n- [ ] Unrelated\n").unwrap();
    held.lease.perform(&held.peer.client, "refreshTodos", json!({})).unwrap();
    held.follow(|state| status(state, "login") == "done");

    assert!(contents(&worker.directory.join("runtime/test-state")).contains(r#""todosDone":["export","login"]"#), "the mark is saved with no turn after it");
    assert_eq!(fs::read_to_string(&todo).unwrap(), "# Atlas\n\n- [ ] Unrelated\n");
    assert!(fs::read_to_string(&done).unwrap().ends_with("  with its header\n- [x] Fix the login form\n"));
}

#[test]
fn a_todo_written_again_after_its_task_ended_stays_open() {
    let (_worker, mut held, folder) = in_project("todos-again", "- [ ] Renew the certificate\n");
    turn(&mut held, &json!([{"id": "renew", "title": "Renew", "status": "done", "todo": "Renew the certificate"}]), 1);
    fs::write(folder.join("TODO.md"), "- [ ] Renew the certificate\n").unwrap();

    turn(&mut held, &json!([{"id": "other", "title": "Other", "status": "done"}]), 2);

    assert_eq!(fs::read_to_string(folder.join("TODO.md")).unwrap(), "- [ ] Renew the certificate\n");
}

#[test]
fn an_agent_whose_done_task_names_no_single_todo_is_told_and_nothing_moves() {
    let todo = "- [ ] Read the first paper\n- [ ] Read the first paper again\n";
    let (_worker, mut held, folder) = in_project("todos-unclear", todo);

    turn(&mut held, &json!([{"id": "read", "title": "Read it", "status": "done", "todo": "Read the first"}]), 1);
    held.follow(|state| state.items.values().any(|item| json!(item.get("hooks")).to_string().contains("no single open line")));

    assert_eq!(fs::read_to_string(folder.join("TODO.md")).unwrap(), todo);
    assert!(!folder.join("DONE.md").exists());
}
