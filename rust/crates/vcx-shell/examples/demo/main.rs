//! Draws the README's demo: a made-up session played in the real page, in a window that is never shown, one picture
//! per frame. `cargo run -p vcx-shell --example demo -- <empty folder>`, then the ffmpeg line it prints writes the GIF.
//! A picture takes a quarter of a second: `<folder> 0 3`, `<folder> 1 3` and `<folder> 2 3` run at once share them.

use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use objc2_foundation::{NSDate, NSRunLoop};
use tao::dpi::LogicalSize;
use tao::event_loop::EventLoopBuilder;
use tao::window::WindowBuilder;
use vcx_model::{SessionState, view};
use vcx_shell::{snapshot, template};
use wry::{BackgroundThrottlingPolicy, WebView, WebViewBuilder};

const WINDOW_SIZE: LogicalSize<f64> = LogicalSize { width: 1280.0, height: 800.0 };
/// A GIF counts its delays in hundredths of a second: 50 ms is a whole number of them.
const FRAME_MS: u64 = 50;
/// The page's own promises run between two steps, so a frame is made of several.
const STEPS_PER_FRAME: u64 = 3;
const KEY_MS: u64 = 50;
const BADGE_MS: u64 = 500;
const WAIT: Duration = Duration::from_secs(30);
const SPIN: f64 = 0.001;

const PROMPT: &str = "Exporting a big report is slow. Find out why and fix it.";
const ANSWER: &str = "⟶ A 40,000-row report now exports in 1.3 s instead of 18.4 s.\n\n\
- Each row opened its own database query; one query now reads them all.\n\
- The file is streamed, so memory stays flat.\n\n\
| Report | Before | After | Memory |\n|---|---|---|---|\n| 1,000 rows | 0.6 s | 0.1 s | 38 MB |\n| 10,000 rows | 4.7 s | 0.4 s | 41 MB |\n| 40,000 rows | 18.4 s | 1.3 s | 42 MB |\n\n\
⟶ Next: Should I add a progress bar to the export button?";

struct Demo {
    webview: WebView,
    posts: Arc<Mutex<Vec<Value>>>,
    serial: Cell<u64>,
    frame: Cell<usize>,
    folder: PathBuf,
    /// Which pictures this run takes: one in `shares`, from `share`.
    share: usize,
    shares: usize,
}

fn spin() {
    NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(SPIN));
}

fn wait(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        spin();
    }
}

impl Demo {
    fn run(&self, script: &str) {
        let done = Arc::new(Mutex::new(None));
        let slot = done.clone();
        self.webview.evaluate_script_with_callback(&format!("(() => {{ try {{ {script}; return 'ok' }} catch (error) {{ return String(error) }} }})()"), move |value| *slot.lock().unwrap() = Some(value)).unwrap();
        wait(script, || done.lock().unwrap().is_some());
        assert_eq!(done.lock().unwrap().as_deref(), Some("\"ok\""), "{script}");
    }

    fn deliver(&self, mut message: Value) {
        self.serial.set(self.serial.get() + 1);
        message["serial"] = json!(self.serial.get());
        self.run(&format!("window.vcx.receive({message})"));
    }

    fn patch(&self, state: &mut SessionState, patch: Value) {
        let changes = state.apply_patch(patch.as_object().unwrap());
        let mut message = view::patch(state, &changes);
        message["type"] = json!("patch");
        self.deliver(message);
    }

    fn play(&self, milliseconds: u64) {
        for _ in 0..milliseconds / FRAME_MS {
            for step in 0..STEPS_PER_FRAME {
                let ms = FRAME_MS * (step + 1) / STEPS_PER_FRAME - FRAME_MS * step / STEPS_PER_FRAME;
                self.run(&format!("demo.step({ms})"));
            }
            if self.frame.get() % self.shares == self.share {
                self.picture();
            }
            self.frame.set(self.frame.get() + 1);
        }
    }

    fn picture(&self) {
        let taken = Rc::new(RefCell::new(None));
        let into = taken.clone();
        snapshot::take(&self.webview, move |png| *into.borrow_mut() = Some(png));
        wait("the picture", || taken.borrow().is_some());
        let png = taken.take().unwrap().unwrap();
        std::fs::write(self.folder.join(format!("{:04}.png", self.frame.get())), png).unwrap();
    }

    fn type_text(&self, text: &str) {
        for (at, letter) in text.char_indices() {
            self.run(&format!("demo.type({:?})", &text[..at + letter.len_utf8()]));
            self.play(KEY_MS);
        }
    }

    /// Shows `shown` on the key badge as `key` goes down; `then` is what the core answers it with.
    fn press(&self, key: &str, shown: &str, then: impl FnOnce()) {
        self.run(&format!("demo.show({shown:?})"));
        self.play(BADGE_MS / 2);
        self.run(&format!("demo.press({key:?})"));
        then();
        self.play(BADGE_MS / 2);
        self.run("demo.show('')");
    }
}

fn step(id: &str, description: &str, command: &str, done: bool) -> Value {
    let mut item = json!({"id": id, "type": "commandExecution", "description": description, "command": command, "status": if done { "completed" } else { "inProgress" }});
    if done {
        item["exitCode"] = json!(0);
    }
    item
}

fn sessions(export: &str, search: &str) -> Value {
    let card = |id: &str, project: &str, task: &str, state: &str| json!({"id": id, "group": format!("/Users/demo/{project}"), "task": task, "state": state, "current": id == "W1"});
    json!({"type": "tasks", "entries": [
        card("W1", "atlas", "Speed up exports", export), card("W2", "atlas", "Rewrite the search", search), card("W3", "atlas", "Upgrade to Postgres 18", "ready"),
        card("W4", "beacon", "Fix the login page", "waiting"), card("W5", "beacon", "Write the release notes", "ready"),
        card("W6", "harbor", "Nightly backups", "pending")]})
}

/// The tasks an answer or a note carries, in the block the page draws in its panel.
fn tasks(done: usize) -> String {
    let list: Vec<Value> = ["Find the slow step", "Read rows in one query", "Stream the file", "Add a progress bar"].iter().enumerate()
        .map(|(at, title)| json!({"id": format!("t{at}"), "title": title, "status": if at < done { "done" } else { "todo" }, "next": format!("{title}?")})).collect();
    format!("\n\n```session-tasks\n{}\n```", json!(list))
}

fn main() {
    let folder = PathBuf::from(std::env::args().nth(1).expect("the folder the pictures go in"));
    let number = |at: usize, or: usize| std::env::args().nth(at).map_or(or, |text| text.parse().expect("a share of the pictures"));
    let event_loop = EventLoopBuilder::<()>::new().build();
    let window = WindowBuilder::new().with_inner_size(WINDOW_SIZE).with_visible(false).build(&event_loop).unwrap();
    let (store, problem) = template::Store::open(None);
    assert!(problem.is_none(), "{problem:?}");
    let posts = Arc::new(Mutex::new(Vec::new()));
    let received = posts.clone();
    let webview = WebViewBuilder::new()
        .with_custom_protocol(template::SCHEME.into(), move |_, request| store.respond(request.uri().host(), request.uri().path()))
        .with_ipc_handler(move |request| received.lock().unwrap().push(serde_json::from_str(request.body()).unwrap_or(Value::Null)))
        .with_background_throttling(BackgroundThrottlingPolicy::Disabled)
        .with_incognito(true)
        .with_initialization_script(include_str!("clock.js"))
        .with_url(template::HOME)
        .build(&window)
        .unwrap();
    let demo = Demo { webview, posts, serial: 0.into(), frame: 0.into(), folder, share: number(2, 0), shares: number(3, 1) };
    wait("the page", || demo.posts.lock().unwrap().iter().any(|post| post["type"] == "ready"));
    play(&demo);
    println!("{} pictures. ffmpeg -framerate {} -i '{}/%04d.png' -vf 'scale=1280:-1:flags=area,split[a][b];[a]palettegen=max_colors=128[p];[b][p]paletteuse=dither=none:diff_mode=rectangle' docs/demo.gif",
        demo.frame.get(), 1000 / FRAME_MS, demo.folder.display());
}

fn play(demo: &Demo) {
    let snapshot = json!({"model": "claude-opus-5-6", "providerLabel": "Claude", "status": "Ready", "ready": true, "busy": false, "cwd": "/Users/demo/atlas", "branch": "main",
        "contextUsed": 21_000, "contextLimit": 1_000_000, "activeMode": "bypass", "effort": "high", "usage": "32% wk - 18% usage",
        "models": ["opus", "fable", "sonnet", "haiku"],
        "modelAliases": {"opus": "claude-opus-5-6", "fable": "claude-fable-5-2", "sonnet": "claude-sonnet-5-6", "haiku": "claude-haiku-5-5"},
        "modelEfforts": {"opus": ["low", "medium", "high", "max"]}, "rows": []});
    let mut state = SessionState::from_snapshot(snapshot.as_object().unwrap());
    let mut full = view::full(&state);
    full["type"] = json!("full");
    demo.deliver(full);
    demo.deliver(sessions("ready", "working"));
    demo.deliver(json!({"type": "settings", "accountId": "claude-work", "accounts": [
        {"id": "claude-work", "name": "Work's Claude", "provider": "claude", "enabled": true, "signedIn": "work@example.com"},
        {"id": "claude-home", "name": "Home's Claude", "provider": "claude", "enabled": true, "signedIn": "home@example.com"},
        {"id": "codex-default", "name": "Codex", "provider": "codex", "enabled": true, "signedIn": "home@example.com"}],
        "qwen": {"url": "http://pc.local:8080/v1/chat/completions", "model": "qwen4"}, "connections": {}}));
    demo.deliver(json!({"type": "quota", "lines": [
        {"agent": "Claude · Work", "fiveHour": "18%", "week": "32% - reset Thu 18h00", "account": "claude-work"},
        {"agent": "Claude · Home", "fiveHour": "4%", "week": "11% - reset Sat 09h00", "account": "claude-home"},
        {"agent": "Codex", "fiveHour": "46%", "week": "58% - reset Fri 12h00", "account": "codex-default"},
        {"agent": "Antigravity · Gemini", "fiveHour": "–", "week": "24% - reset Sun 09h05", "account": "agy"}]}));
    demo.deliver(json!({"type": "machine", "ram": {"used": 21_u64 << 30, "total": 36_u64 << 30}, "disk": {"free": 412_000_000_000_u64, "total": 1_000_000_000_000_u64}, "details": null}));
    demo.deliver(json!({"type": "todos", "project": "Atlas", "items": [
        {"id": "a", "text": "Dark mode for the dashboard"}, {"id": "b", "text": "Invite links that expire"}, {"id": "c", "text": "Move the images to a CDN"}]}));
    for _ in 0..40 {
        demo.run("demo.step(50)");
    }

    demo.play(1000);
    demo.type_text(PROMPT);
    demo.play(300);
    demo.press("Enter", "↵", || {
        demo.patch(&mut state, json!({"meta": {"busy": true, "status": "Working"}, "items": [{"id": "u1", "type": "userMessage", "content": [{"type": "text", "text": PROMPT}]}],
            "rowUpdates": [{"id": "R1", "kind": "user", "itemIDs": ["u1"]}], "rowOrder": ["R1"]}));
        demo.deliver(sessions("working", "working"));
    });
    demo.play(1100);

    work(demo, &mut state, "R2", &[("s1", "Time an export of 40,000 rows", "cargo run --release -- export --rows 40000"), ("s2", "Read the export code", "sed -n 1,120p src/export.rs")]);
    demo.patch(&mut state, json!({"items": [{"id": "n1", "type": "agentMessage", "thought": true, "endedTurn": false, "text": format!("The export runs one database query per row: 40,000 of them.{}", tasks(1))}],
        "rowUpdates": [{"id": "R3", "kind": "assistant", "itemIDs": ["n1"]}], "rowOrder": ["R1", "R2", "R3"]}));
    demo.play(1800);

    demo.patch(&mut state, json!({"meta": {"permissions": [{"id": "P1", "rpcID": 7, "method": "item/tool/requestUserInput", "params": {"questions": [
        {"id": "file", "header": "Export", "question": "Should big reports download at once, or arrive by mail when ready?", "options": [
            {"label": "Download at once (Recommended)", "description": "Streamed as it is written, nothing to wait for."},
            {"label": "Send by mail", "description": "Survives a closed tab, needs a mail queue."}]}]}}]}}));
    demo.deliver(sessions("waiting", "ready"));
    demo.play(2400);
    demo.press("1", "1", || {
        demo.patch(&mut state, json!({"meta": {"permissions": []}}));
        demo.deliver(sessions("working", "ready"));
    });
    demo.play(500);

    work(demo, &mut state, "R4", &[("s3", "Read every row in one query", "git apply one-query.patch"), ("s4", "Stream the file as it is written", "git apply stream.patch"), ("s5", "Run the tests", "cargo test export")]);
    demo.patch(&mut state, json!({"meta": {"busy": false, "status": "Ready", "contextUsed": 64_000}, "items": [{"id": "a1", "type": "agentMessage", "endedTurn": true, "text": format!("{ANSWER}{}", tasks(3))}],
        "rowUpdates": [{"id": "R5", "kind": "assistant", "itemIDs": ["a1"]}], "rowOrder": ["R1", "R2", "R3", "R4", "R5"]}));
    demo.deliver(sessions("ready", "ready"));
    demo.play(4500);

    demo.type_text("/");
    demo.play(900);
    demo.type_text("/model");
    demo.play(300);
    demo.press("Enter", "↵", || demo.deliver(json!({"type": "commandQuery", "text": "/model "})));
    demo.play(1000);
    demo.press("Enter", "↵", || ());
    demo.play(2000);
    demo.press("Escape", "esc", || demo.run("demo.type('')"));
    demo.play(1500);
}

/// The agent's commands, one after the other, in one row.
fn work(demo: &Demo, state: &mut SessionState, row: &str, steps: &[(&str, &str, &str)]) {
    const STEP_MS: u64 = 1100;
    for at in 0..steps.len() {
        let (id, description, command) = steps[at];
        let mut items = vec![step(id, description, command, false)];
        if let Some((id, description, command)) = at.checked_sub(1).map(|before| steps[before]) {
            items.push(step(id, description, command, true));
        }
        let ids: Vec<&str> = steps[..=at].iter().map(|(id, ..)| *id).collect();
        let order: Vec<String> = (1..=row[1..].parse().unwrap()).map(|n: u32| format!("R{n}")).collect();
        demo.patch(state, json!({"items": items, "rowUpdates": [{"id": row, "kind": "activity", "itemIDs": ids}], "rowOrder": order}));
        demo.play(STEP_MS);
    }
    let (id, description, command) = steps[steps.len() - 1];
    demo.patch(state, json!({"items": [step(id, description, command, true)]}));
}
