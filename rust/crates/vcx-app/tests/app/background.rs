//! Background sessions: no window, attached to no other session, listed in the window they report to with how each one goes.

use super::*;

/// A run whose workers save their conversations, as an installed worker does.
fn run_with_records(name: &str) -> Run {
    let run = Run::new(name);
    fs::write(run.root.join("command.json"), json!(fake(&[RECORDS_AGENT])).to_string()).unwrap();
    let codex = run.root.join("state/home/.codex");
    for folder in [&codex, &run.root.join("state/runtime"), &run.root.join("shared")] {
        fs::create_dir_all(folder).unwrap();
        fs::set_permissions(folder, fs::Permissions::from_mode(PRIVATE_FOLDER)).unwrap();
    }
    fs::write(run.root.join("state/runtime").join(NATIVE_HISTORY_FLAG), "").unwrap();
    fs::write(run.root.join("shared/settings.json"), json!({"accounts": [{"id": "codex-fixture", "name": "Fixture", "provider": "codex", "home": codex}]}).to_string()).unwrap();
    run
}

/// Starts the app on one window that has answered, and gives its id.
fn start_with_window(run: &mut Run) -> String {
    let folder = run.folder("sweep");
    run.start(&["--cwd", folder.to_str().unwrap(), "sweep"]);
    windows(&run.wait_for(|report| windows(report).len() == 1 && drew_turns(&windows(report)[0], 1)))[0]["sessionId"].as_str().unwrap().to_owned()
}

fn in_background(run: &Run, arguments: &[&str]) -> String {
    let done = run.cli(arguments);
    assert!(done.status.success(), "{}", text(&done));
    String::from_utf8_lossy(&done.stdout).trim().to_owned()
}

/// What window `id` shows of its background sessions: each one's state and words.
fn shown<'a>(report: &'a Value, id: &str) -> Vec<(&'a str, &'a str)> {
    let window = windows(report).iter().find(|window| window["sessionId"] == id);
    window.and_then(|window| window["page"]["background"].as_array()).into_iter().flatten().map(|card| (card["state"].as_str().unwrap(), card["text"].as_str().unwrap())).collect()
}

fn shows(report: &Value, id: &str, states: &[&str]) -> bool {
    shown(report, id).iter().map(|(state, _)| *state).eq(states.iter().copied())
}

/// Kills workers alone: `Run::kill_workers` also takes an app whose arguments name the run's folder.
fn kill(workers: impl IntoIterator<Item = i64>) {
    for pid in workers {
        // SAFETY: the pid was named by a worker on this run's own socket.
        unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    }
}

fn click(run: &Run, window: &str) {
    run.ask(&json!({"evaluate": {"to": window, "script": "document.querySelector('#background .card').click(), true"}})).unwrap();
}

#[test]
fn keeps_a_window_sent_to_the_background_running_listed_with_its_state_and_opens_it_on_a_click() {
    let mut run = Run::new("bg-send");
    let home = start_with_window(&mut run);
    let sent = open(&run, &run.folder("sent"), "fixture:hold");
    run.wait_for(|report| windows(report).iter().any(|win| win["sessionId"] == sent && win["state"] == "working"));
    let workers = run.worker_pids();

    in_background(&run, &["--background-session", &sent, "--report-to", &home]);

    let listed = run.wait_for(|report| windows(report).len() == 1 && shows(report, &home, &["working"]));
    assert_eq!(shown(&listed, &home), [("working", "Working")]);
    assert_eq!(run.worker_pids().len(), workers.len(), "its worker stopped with its window");
    assert!(run.ask(&json!({"linkedSessions": {"host": home}})).unwrap()["sessions"].as_array().unwrap().is_empty(), "it is attached to a window");

    click(&run, &home);
    run.wait_for(|report| shows(report, &home, &[]) && windows(report).iter().any(|win| win["sessionId"] == sent && win["state"] == "working"));
}

#[test]
fn shows_a_background_session_that_asks_as_waiting_on_him_through_a_dead_worker_and_an_app_restart() {
    let mut run = run_with_records("bg-asks");
    let home = start_with_window(&mut run);
    let id = in_background(&run, &["--start-background", run.folder("asks").to_str().unwrap(), "--report-to", &home, "fixture:asks"]);
    run.wait_for(|report| shows(report, &home, &["waiting"]));
    let old = run.worker_pids();

    kill(run.worker_pids());

    run.wait_for(|report| shows(report, &home, &["waiting"]) && run.worker_pids().len() == old.len() && run.worker_pids().iter().all(|pid| !old.contains(pid)));
    run.kill_app();
    run.start(&[]);
    run.wait_for(|report| shows(report, &home, &["waiting"]));
    click(&run, &home);
    run.wait_for(|report| shows(report, &home, &[]) && windows(report).iter().any(|win| win["sessionId"] == id && drew_turns(win, 1)));
}

#[test]
fn shows_a_background_session_whose_worker_dies_mid_turn_as_crashed_until_cleared() {
    let mut run = Run::new("bg-crash");
    let home = start_with_window(&mut run);
    let kept = run.worker_pids();
    in_background(&run, &["--start-background", run.folder("dies").to_str().unwrap(), "--report-to", &home, "fixture:hold"]);
    run.wait_for(|report| shows(report, &home, &["working"]));

    kill(run.worker_pids().into_iter().filter(|pid| !kept.contains(pid)));

    let crashed = run.wait_for(|report| shows(report, &home, &["crashed"]));
    assert!(shown(&crashed, &home)[0].1.contains("Its worker died mid-turn"), "{:?}", shown(&crashed, &home));
    run.wait_for(|_| run.ask(&json!({"evaluate": {"to": home, "script": "!document.querySelector('#background .clear').hidden"}})).is_some_and(|shown| shown.to_string().contains("true")));
    run.ask(&json!({"evaluate": {"to": home, "script": "document.querySelector('#background .clear').click(), true"}})).unwrap();
    run.wait_for(|report| shows(report, &home, &[]));
}

#[test]
fn reports_once_every_background_session_has_stopped_with_the_crashed_one_named() {
    let mut run = run_with_records("bg-report");
    let home = start_with_window(&mut run);
    let folder = run.folder("group");
    let folder = folder.to_str().unwrap();
    let kept = run.worker_pids();
    in_background(&run, &["--start-background", folder, "--report-to", &home, "fixture:hold"]);
    run.wait_for(|report| shows(report, &home, &["working"]));
    let held: Vec<i64> = run.worker_pids().into_iter().filter(|pid| !kept.contains(pid)).collect();

    in_background(&run, &["--start-background", folder, "--report-to", &home, "fixture:echo parser ported"]);
    run.wait_for(|report| shown(report, &home).iter().any(|(state, _)| *state == "done"));
    thread::sleep(HELD_FOR);
    assert!(drew_turns(windows(&run.report().unwrap()).iter().find(|win| win["sessionId"] == home).unwrap(), 1), "reported while one still ran");
    kill(held);

    let told = run.wait_for(|report| windows(report).iter().any(|win| win["sessionId"] == home && drew_turns(win, 2)));
    let rows = windows(&told)[0]["page"]["rows"].to_string();
    assert!(rows.contains("Every background session you sent has stopped (2)") && rows.contains("parser ported") && rows.contains("State: crashed"), "{rows}");
    run.wait_for(|report| shows(report, &home, &["crashed"]));
    thread::sleep(HELD_FOR);
    assert!(drew_turns(&windows(&run.report().unwrap())[0], 2), "reported twice");
}

#[test]
fn keeps_background_sessions_through_a_live_update() {
    let worker = vcx_testkit::built_worker();
    let mut run = Run::on("bg-update", &worker);
    let home = start_with_window(&mut run);
    let id = in_background(&run, &["--start-background", run.folder("long").to_str().unwrap(), "--report-to", &home, "fixture:hold"]);
    run.wait_for(|report| shows(report, &home, &["working"]));
    let (pid, workers) = (run.app.as_ref().unwrap().id(), run.worker_pids().len());

    // SAFETY: this is the windowless frontend started by this test.
    unsafe { libc::kill(pid as i32, libc::SIGUSR1) };

    assert!(run.wait_for_exit(), "the old build did not hand over");
    run.wait_for(|report| report["pid"] != pid && shows(report, &home, &["working"]));
    assert_eq!(run.worker_pids().len(), workers);
    let listed: Value = serde_json::from_slice(&run.cli(&["--background-sessions"]).stdout).unwrap();
    assert_eq!((listed.as_array().unwrap().len(), &listed[0]["sessionId"]), (1, &json!(id)));
}

#[test]
fn lists_background_sessions_only_where_they_report_and_gives_them_a_card_once_that_window_closes() {
    let mut run = run_with_records("bg-host");
    let home = start_with_window(&mut run);
    let other = open(&run, &run.folder("other"), "other");
    run.wait_for(|report| windows(report).iter().any(|win| win["sessionId"] == other && drew_turns(win, 1)));
    let id = in_background(&run, &["--start-background", run.folder("long").to_str().unwrap(), "--report-to", &home, "fixture:hold"]);
    let listed = run.wait_for(|report| shows(report, &home, &["working"]));
    assert!(shows(&listed, &other, &[]), "listed in a window it does not report to");

    let closed = run.cli(&["--close", &home]);

    assert!(closed.status.success(), "{}", text(&closed));
    run.wait_for(|report| windows(report).len() == 1 && windows(report)[0]["page"]["tasks"].as_array().is_some_and(|cards| cards.iter().any(|card| card["state"] == "detached")));
    let left: Value = serde_json::from_slice(&run.cli(&["--background-sessions"]).stdout).unwrap();
    assert_eq!(left, json!([]), "{id} still runs for a window that is gone");
}
