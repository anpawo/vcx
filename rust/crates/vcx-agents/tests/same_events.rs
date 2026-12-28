//! Each provider's turn, recorded (Codex, Claude) or written by hand (agy, Qwen), read into the
//! typed events of `codex app-server`: the session sees the same turn whichever agent ran it.

mod common;

use common::*;
use serde_json::json;
use vcx_agents::agy::stream::AgyStream;
use vcx_agents::claude::stream::ClaudeStream;
use vcx_agents::hooks::Fed;
use vcx_agents::shape::Effect;
use vcx_agents::{Event, Inbound, Kind, Object, TurnStatus, protocol};

#[test]
fn reads_the_recorded_codex_turn_into_the_shared_steps() {
    let inbound: Vec<Inbound> = received("codex-turn.jsonl").into_iter().map(protocol::parse).collect();

    let steps = steps(&inbound);

    ends_like_every_provider(&steps);
    assert!(!inbound.iter().any(|message| matches!(message, Inbound::Invalid(_))));
}

#[test]
fn reads_the_recorded_claude_turn_into_the_shared_steps() {
    let lines = recording("claude-turn.jsonl");
    let user = lines.iter().find(|(dir, message)| dir == "send" && message["type"] == "user").unwrap().1.clone();
    let mut stream = ClaudeStream::new(PROJECT, "ask", claude_paths());

    let (line, mut effects) = stream.prompt(user["uuid"].as_str().unwrap(), user["message"]["content"].as_array().unwrap().clone(), false, false);
    for message in received("claude-turn.jsonl") {
        effects.extend(stream.receive(&message));
    }
    let inbound = events(effects);
    let steps = steps(&inbound);

    assert_eq!(line["message"], user["message"]);
    ends_like_every_provider(&steps);
    assert_eq!(steps.iter().filter(|step| *step == "turn started").count(), 1, "the replayed prompt opens no second turn: {steps:?}");
    let thread = stream.thread.clone();
    assert!(inbound.iter().all(|message| match message {
        Inbound::Event(event) => event.thread_id.as_deref() == Some(thread.as_str()),
        _ => true,
    }));
}

#[test]
fn says_claude_answered_at_its_last_word_unless_a_prompt_waits() {
    let ended = json!({"type": "stream_event", "event": {"type": "message_delta", "delta": {"stop_reason": "end_turn"}}});
    let begun = json!({"type": "stream_event", "event": {"type": "message_start", "message": {"id": "m"}}});
    let tool = json!({"type": "stream_event", "event": {"type": "message_delta", "delta": {"stop_reason": "tool_use"}}});
    let mut stream = ClaudeStream::new(PROJECT, "ask", claude_paths());
    stream.prompt("one", Vec::new(), false, false);
    let mut said = |message: &serde_json::Value| -> Vec<bool> {
        events(stream.receive(message.as_object().unwrap())).iter().filter_map(|message| match message {
            Inbound::Event(event) if event.method() == "vcx/answered" => event.params()["answered"].as_bool(),
            _ => None,
        }).collect()
    };

    let told = [said(&tool), said(&ended), said(&begun), said(&begun)];
    let queued = json!({"type": "command_lifecycle", "command_uuid": "one", "state": "queued"});
    said(&queued);

    assert_eq!(told, [vec![], vec![true], vec![false], vec![]]);
    assert_eq!(said(&ended), Vec::<bool>::new());
}

#[test]
fn reads_an_agy_turn_into_the_shared_steps_and_asks_before_the_command() {
    let lines = received("agy-turn.jsonl");
    let mut stream = AgyStream::new(PROJECT);
    stream.bypass = false;
    stream.opened(lines[1]["result"].as_object().unwrap(), None).unwrap();

    let (turn, started) = stream.start_turn();
    let (mut effects, mut asked, mut answer) = (vec![started], None, None);
    for message in &lines[3..] {
        for effect in stream.receive(message) {
            match effect {
                Effect::Resolve { request_id, outcome } if request_id == "4" => effects.extend(stream.finish_turn(&turn, outcome.as_ref().map_err(String::as_str))),
                Effect::Event(event) if event.contains_key("id") => {
                    let id = event["id"].as_str().unwrap().to_owned();
                    asked = Some(protocol::parse(event));
                    for reply in stream.respond(&id, json!({"decision": "accept"}).as_object().unwrap()) {
                        match reply {
                            Effect::Write(line) => answer = Some(line),
                            other => effects.push(other),
                        }
                    }
                }
                other => effects.push(other),
            }
        }
    }
    let inbound = events(effects);
    let steps = steps(&inbound);

    assert_eq!(stream.thread, "agy:00000000-0000-4000-8000-000000000001");
    assert_eq!(stream.models, ["gemini-3-pro", "gemini-3-flash"]);
    let Some(Inbound::Request { method, params, .. }) = asked else { panic!("agy's permission reaches the session as a request") };
    assert_eq!((method.as_str(), params["command"].as_str()), ("item/commandExecution/requestApproval", Some("echo vcx")));
    assert_eq!(answer.unwrap()["result"]["outcome"]["optionId"], "proceed_once");
    assert_eq!(steps, ["turn started", "message: I will run it once.", "command: vcx (completed)", "message: done", "turn Completed"]);
    assert!(inbound.iter().any(|message| matches!(message, Inbound::Event(event) if event.method() == "vcx/tokens")));
}

#[test]
fn ends_an_agy_turn_stopped_mid_command_as_interrupted_with_the_command_failed() {
    let lines = received("agy-turn.jsonl");
    let mut stream = AgyStream::new(PROJECT);
    stream.opened(lines[1]["result"].as_object().unwrap(), None).unwrap();
    let (turn, started) = stream.start_turn();
    let mut effects = vec![started];
    effects.extend(stream.receive(&lines[6]));

    effects.extend(stream.finish_turn(&turn, Ok(json!({"stopReason": "cancelled"}).as_object().unwrap())));
    let inbound = events(effects);

    let steps = steps(&inbound);
    assert_eq!(steps.last().map(String::as_str), Some("turn Interrupted"));
    let failed = inbound.iter().any(|message| matches!(message, Inbound::Event(Event { kind: Kind::ItemCompleted { item }, .. }) if item["status"] == "failed"));
    assert!(failed, "the running command closes as failed: {steps:?}");
    assert!(matches!(&inbound.last(), Some(Inbound::Event(Event { kind: Kind::TurnCompleted { status: TurnStatus::Interrupted, .. }, .. }))));
}

#[test]
fn keeps_the_turn_open_for_a_prompt_claude_queued_while_it_wrote_the_answer() {
    let mut stream = ClaudeStream::new(PROJECT, "ask", claude_paths());
    let text = |words: &str| vec![json!({"type": "text", "text": words})];
    let line = |value: serde_json::Value| value.as_object().unwrap().clone();
    let (_, mut effects) = stream.prompt("A", text("why?"), false, false);
    effects.extend(stream.prompt("B", text("and then?"), true, false).1);

    for message in [
        json!({"type": "command_lifecycle", "command_uuid": "B", "state": "queued"}),
        json!({"type": "result", "subtype": "success", "user_message_uuids": ["A"], "queued_turn_count": 0}),
        json!({"type": "command_lifecycle", "command_uuid": "A", "state": "completed"}),
        json!({"type": "command_lifecycle", "command_uuid": "B", "state": "started"}),
    ] {
        effects.extend(stream.receive(&line(message)));
    }
    let after_first = steps(&events(std::mem::take(&mut effects)));
    effects.extend(stream.receive(&line(json!({"type": "result", "subtype": "success", "user_message_uuids": ["B"], "queued_turn_count": 0}))));
    let after_second = steps(&events(effects));

    assert!(!after_first.iter().any(|step| step.starts_with("turn Completed")), "{after_first:?}");
    assert_eq!(after_second, ["turn Completed"]);
}

#[test]
fn keeps_the_turn_open_through_the_empty_result_a_resumed_claude_gives_a_stopped_background_task() {
    let mut stream = ClaudeStream::new(PROJECT, "ask", claude_paths());
    let line = |value: serde_json::Value| value.as_object().unwrap().clone();
    let (_, mut effects) = stream.prompt("A", vec![json!({"type": "text", "text": "so?"})], false, false);

    // Recorded from claude --resume after the previous process left a background shell running.
    for message in [
        json!({"type": "system", "subtype": "task_notification", "task_id": "bz2dhca1c", "status": "stopped"}),
        json!({"type": "command_lifecycle", "command_uuid": "A", "state": "queued"}),
        json!({"type": "system", "subtype": "init", "model": "claude-opus-5-5"}),
        json!({"type": "result", "subtype": "success", "is_error": false, "num_turns": 0, "queued_turn_count": 0}),
        json!({"type": "command_lifecycle", "command_uuid": "A", "state": "started"}),
    ] {
        effects.extend(stream.receive(&line(message)));
    }
    let before_answer = steps(&events(std::mem::take(&mut effects)));
    effects.extend(stream.receive(&line(json!({"type": "result", "subtype": "success", "user_message_uuids": ["A"], "num_turns": 1, "queued_turn_count": 0}))));
    let after_answer = steps(&events(effects));

    assert!(!before_answer.iter().any(|step| step.starts_with("turn Completed")), "{before_answer:?}");
    assert_eq!(after_answer, ["turn Completed"]);
}

#[test]
fn reports_a_turn_claude_failed_for_want_of_a_login_without_showing_its_text_as_an_answer() {
    let mut stream = ClaudeStream::new(PROJECT, "ask", claude_paths());
    let prompt = json!([{"type": "text", "text": "hi"}]).as_array().unwrap().clone();
    let (_, mut effects) = stream.prompt("A", prompt, false, false);

    for message in [
        json!({"type": "assistant", "message": {"id": "m1", "model": "<synthetic>", "role": "assistant", "content": [{"type": "text", "text": "Not logged in · Please run /login"}]}, "error": "authentication_failed", "is_api_error_message": true, "api_error": "no_credential"}),
        json!({"type": "result", "subtype": "success", "is_error": true, "result": "Not logged in · Please run /login", "terminal_reason": "api_error", "user_message_uuids": ["A"], "queued_turn_count": 0}),
    ] {
        effects.extend(stream.receive(message.as_object().unwrap()));
    }

    let sent: Vec<_> = effects.into_iter().filter_map(|effect| if let Effect::Event(event) = effect { Some(event) } else { None }).collect();
    let ended = sent.iter().find(|event| event["method"] == "turn/completed").expect("the turn ends");
    assert_eq!(ended["params"]["turn"]["error"]["signedOut"], true, "{ended:?}");
    assert!(!sent.iter().any(|event| event["params"]["item"]["type"] == "agentMessage"), "{sent:?}");
}

#[test]
fn marks_a_message_as_a_thought_once_a_tool_call_starts_after_it() {
    let line = |value: serde_json::Value| value.as_object().unwrap().clone();
    let stream_event = |event: serde_json::Value| line(json!({"type": "stream_event", "event": event}));
    let text_block = stream_event(json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": "Now the amend."}}));
    let tool_block = stream_event(json!({"type": "content_block_start", "index": 1, "content_block": {"type": "tool_use", "id": "tool1", "name": "Bash"}}));
    let written = line(json!({"type": "assistant", "message": {"id": "M1", "content": [{"type": "text", "text": "Now the amend."}]}}));
    let thoughts = |messages: [&Object; 4]| {
        let mut stream = ClaudeStream::new(PROJECT, "ask", claude_paths());
        let effects = messages.into_iter().flat_map(|message| stream.receive(message)).collect();
        events(effects).into_iter().filter_map(|message| match message {
            Inbound::Event(Event { kind: Kind::ItemStarted { item } | Kind::ItemCompleted { item }, .. }) => Some((item["text"].clone(), item.get("thought") == Some(&json!(true)))),
            _ => None,
        }).collect::<Vec<_>>()
    };
    let opened = stream_event(json!({"type": "message_start", "message": {"id": "M1"}}));

    let written_first = thoughts([&opened, &text_block, &written, &tool_block]);
    let tool_first = thoughts([&opened, &text_block, &tool_block, &written]);

    assert_eq!(written_first, [(json!("Now the amend."), false), (json!("Now the amend."), false), (json!("Now the amend."), true)]);
    assert_eq!(tool_first, [(json!("Now the amend."), false), (json!("Now the amend."), true)]);
}

#[test]
fn shows_a_hook_system_message_as_a_warning() {
    let mut stream = ClaudeStream::new(PROJECT, "ask", claude_paths());
    let stdout = json!({"systemMessage": "ERRORS.md outgrew its room"}).to_string();
    let line = json!({"type": "system", "subtype": "hook_response", "hook_event": "SessionStart", "stdout": stdout});

    let inbound = events(stream.receive(line.as_object().unwrap()));

    let shown: Vec<String> = inbound.into_iter().filter_map(|message| match message {
        Inbound::Event(Event { kind: Kind::Warning { message }, .. }) => message,
        _ => None,
    }).collect();
    assert_eq!(shown, ["ERRORS.md outgrew its room"]);
}

#[test]
fn reports_what_a_tool_hook_gave_claude_without_showing_its_message_as_a_warning() {
    let mut stream = ClaudeStream::new(PROJECT, "ask", claude_paths());
    let stdout = json!({"systemMessage": "for him", "hookSpecificOutput": {"hookEventName": "PreToolUse", "additionalContext": "use grep -r"}}).to_string();
    let line = json!({"type": "system", "subtype": "hook_response", "hook_event": "PreToolUse", "hook_name": "PreToolUse:Bash", "exit_code": 0, "outcome": "success", "stdout": stdout});

    let kinds: Vec<Kind> = events(stream.receive(line.as_object().unwrap())).into_iter().filter_map(|message| match message {
        Inbound::Event(event) => Some(event.kind),
        _ => None,
    }).collect();

    assert_eq!(kinds, [Kind::HookFed { hook: Fed { event: "PreToolUse".into(), tool: Some("Bash".into()), text: "use grep -r".into() } }]);
}

#[test]
fn keeps_claude_awake_until_its_scheduled_wakeup_has_fired() {
    let mut stream = ClaudeStream::new(PROJECT, "ask", claude_paths());
    let line = |value: serde_json::Value| value.as_object().unwrap().clone();
    let wakeup = json!({"type": "assistant", "message": {"id": "m1", "content": [{"type": "tool_use", "id": "t1", "name": "ScheduleWakeup", "input": {"delaySeconds": 1200}}]}});
    let scheduled = json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "t1", "content": "scheduled"}]}});
    let now = std::time::Instant::now();

    stream.receive(&line(wakeup));
    stream.receive(&line(scheduled));

    assert!(!stream.may_sleep(now));
    assert!(stream.may_sleep(now + std::time::Duration::from_secs(1200 + 120)));
}

#[test]
fn names_each_background_task_and_keeps_when_it_was_first_listed() {
    let mut stream = ClaudeStream::new(PROJECT, "ask", claude_paths());
    let line = |value: serde_json::Value| value.as_object().unwrap().clone();
    let agent = json!({"task_id": "a1", "task_type": "local_agent", "subagent_type": "Explore", "description": "Map the readers"});
    let shell = json!({"task_id": "b1", "task_type": "local_bash", "description": "cargo build"});
    let watcher = json!({"task_id": "w1", "task_type": "monitor", "description": "watch", "ambient": true});
    let listed = |effects: Vec<Effect>| match effects.into_iter().last() {
        Some(Effect::Event(event)) => event["params"]["tasks"].clone(),
        _ => serde_json::Value::Null,
    };

    let first = listed(stream.receive(&line(json!({"type": "system", "subtype": "background_tasks_changed", "tasks": [agent]}))));
    let stepped = listed(stream.receive(&line(json!({"type": "system", "subtype": "task_progress", "task_id": "a1", "description": "Map the readers", "last_tool_name": "Grep"}))));
    let second = listed(stream.receive(&line(json!({"type": "system", "subtype": "background_tasks_changed", "tasks": [agent, shell, watcher]}))));

    assert_eq!((&first[0]["agent"], &first[0]["description"], &first[0]["kind"]), (&json!("Explore"), &json!("Map the readers"), &json!("local_agent")));
    assert_eq!(stepped[0]["step"], "Grep");
    assert_eq!(second.as_array().map(Vec::len), Some(2), "a watcher is no activity");
    assert_eq!((&second[0]["startedAt"], &second[0]["step"]), (&first[0]["startedAt"], &json!("Grep")));
    assert_eq!(second[1]["id"], "b1");
}

#[test]
fn keeps_claude_awake_while_a_background_task_runs() {
    let mut stream = ClaudeStream::new(PROJECT, "ask", claude_paths());
    let tasks = |count: usize| json!({"type": "system", "subtype": "background_tasks_changed", "tasks": vec![json!({}); count]}).as_object().unwrap().clone();
    let now = std::time::Instant::now();

    stream.receive(&tasks(1));
    let with_task = stream.may_sleep(now);
    stream.receive(&tasks(0));

    assert!(!with_task);
    assert!(stream.may_sleep(now));
}

#[test]
fn keeps_a_user_only_skill_that_reload_skills_leaves_out() {
    let launched = [json!({"name": "sm", "description": "Shorten (user)"}), json!({"name": "ck", "description": "Old (user)"}), json!({"name": "help", "description": "Help"})];
    let fresh = [json!({"name": "ck", "description": "Commit (user)"}), json!({"name": "new", "description": "New (user)"})];

    let commands = vcx_agents::claude::stream::reloaded_commands(&launched, &fresh);

    let listed: Vec<(&str, &str)> = commands.iter().map(|c| (c["name"].as_str().unwrap(), c["description"].as_str().unwrap())).collect();
    assert_eq!(listed, [("sm", "Shorten (user)"), ("help", "Help"), ("ck", "Commit (user)"), ("new", "New (user)")]);
}

fn phone_stream(messages: &[serde_json::Value], stream: &mut ClaudeStream) -> Vec<Effect> {
    messages.iter().flat_map(|message| stream.receive(message.as_object().unwrap())).collect()
}

fn lifecycle(state: &str) -> serde_json::Value {
    json!({"type": "command_lifecycle", "command_uuid": "P", "state": state})
}

fn echo() -> serde_json::Value {
    json!({"type": "user", "uuid": "P", "isReplay": true, "origin": {"kind": "human"}, "message": {"role": "user", "content": "hello"}})
}

fn methods(effects: &[Effect]) -> Vec<String> {
    effects.iter().filter_map(|effect| match effect {
        Effect::Event(event) => event["method"].as_str().filter(|method| *method != "vcx/userQueue").map(str::to_owned),
        _ => None,
    }).collect()
}

#[test]
fn shows_a_phone_prompt_before_claude_gives_its_copy_and_only_once() {
    let mut stream = ClaudeStream::new(PROJECT, "ask", claude_paths());

    let shown = stream.remote_prompt("P", vec![json!({"type": "text", "text": "hello"})], true);
    let started = phone_stream(&[lifecycle("queued"), lifecycle("started")], &mut stream);
    let echoed = phone_stream(&[echo()], &mut stream);
    let ended = phone_stream(&[json!({"type": "result", "subtype": "success", "user_message_uuids": ["P"], "queued_turn_count": 0}), lifecycle("completed")], &mut stream);

    assert!(matches!(&shown[..], [Effect::Event(event)] if event["params"]["item"]["queued"] == true && event["params"]["item"]["id"] == "P"));
    assert_eq!((methods(&started), methods(&echoed)), (vec!["turn/started".to_owned()], vec![]));
    assert_eq!(methods(&ended), ["turn/completed"]);
}

#[test]
fn leaves_a_phone_prompt_claude_already_gave_as_it_is() {
    let mut stream = ClaudeStream::new(PROJECT, "ask", claude_paths());

    let echoed = phone_stream(&[lifecycle("started"), echo()], &mut stream);
    let late = stream.remote_prompt("P", vec![json!({"type": "text", "text": "hello"})], true);

    assert_eq!(methods(&echoed), ["turn/started", "item/completed"]);
    assert!(late.is_empty());
}

#[test]
fn takes_claudes_copy_of_a_phone_prompt_whose_file_is_missing() {
    let mut stream = ClaudeStream::new(PROJECT, "ask", claude_paths());
    stream.remote_prompt("P", vec![json!({"type": "text", "text": "[a.jpg]"})], false);

    let effects = phone_stream(&[lifecycle("started"), echo()], &mut stream);

    assert_eq!(methods(&effects), ["turn/started", "item/completed"]);
}

#[test]
fn ends_the_turn_of_a_phone_command_that_has_no_result() {
    let mut stream = ClaudeStream::new(PROJECT, "ask", claude_paths());
    stream.remote_prompt("P", vec![json!({"type": "text", "text": "/x"})], true);

    let effects = phone_stream(&[lifecycle("started"), lifecycle("completed")], &mut stream);

    assert_eq!(methods(&effects), ["turn/started", "turn/completed"]);
}

#[test]
fn marks_only_a_prompt_he_typed_as_his_and_shows_no_second_copy_when_its_echo_comes_late() {
    let mut stream = ClaudeStream::new(PROJECT, "ask", claude_paths());
    let words = || vec![json!({"type": "text", "text": "hello"})];

    let (typed, _) = stream.prompt("P", words(), false, true);
    let (other, _) = stream.prompt("Q", words(), true, false);
    phone_stream(&[json!({"type": "result", "subtype": "success", "user_message_uuids": ["P", "Q"], "queued_turn_count": 0})], &mut stream);
    let late = phone_stream(&[echo()], &mut stream);

    assert_eq!(typed["origin"], json!({"kind": "human"}));
    assert!(!other.contains_key("origin"));
    assert!(!methods(&late).contains(&"item/completed".to_owned()));
}
