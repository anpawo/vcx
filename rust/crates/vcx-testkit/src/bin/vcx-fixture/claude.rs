//! Two Claudes in stream-json: one that answers each prompt with its own words, one that tells what its hook gave it.

use crate::wire::{messages, receive, send};
use serde_json::{Value, json};
use std::process::ExitCode;

/// The prompt answered with the name VCX last gave the session.
const NAME: &str = "fixture:name";
/// The prompt during which his phone renames the session to what follows.
const RENAMED: &str = "fixture:renamed ";

pub fn run(_: &[String]) -> ExitCode {
    let (mut name, mut turns) = (String::new(), 0);
    for message in messages() {
        match message["type"].as_str() {
            Some("control_request") => {
                if message["request"]["subtype"] == "rename_session" {
                    name = message["request"]["title"].as_str().unwrap_or_default().to_owned();
                }
                control(&message);
            }
            Some("user") => {
                turns += 1;
                let texts = texts(&message);
                if let Some(title) = texts.iter().find_map(|text| text.strip_prefix(RENAMED)) {
                    send(&json!({"type": "system", "subtype": "session_title_changed", "title": title, "renamed_remotely": true}));
                }
                turn(turns, &if texts.iter().any(|text| text == NAME) { name.clone() } else { texts.concat() });
            }
            _ => {}
        }
    }
    ExitCode::SUCCESS
}

fn control(message: &Value) {
    let request = &message["request"];
    let response = match request["subtype"].as_str() {
        Some("set_permission_mode") => json!({"mode": request["mode"]}),
        Some("apply_flag_settings") => json!({"settings": request["settings"]}),
        Some("initialize") => json!({
            "commands": [{"name": "fixture-skill", "description": "Fixture skill", "aliases": ["fixture-alias"]}],
            "models": [{"value": "default", "resolvedModel": "fixture-claude-1"}, {"value": "fixture-claude", "resolvedModel": "fixture-claude-1"}],
            "current_permission_mode": "bypassPermissions",
        }),
        _ => json!({"mcpServers": [{"name": "fixture-mcp", "status": "connected"}]}),
    };
    send(&json!({"type": "control_response", "response": {"subtype": "success", "request_id": message["request_id"], "response": response}}));
}

fn turn(number: usize, answer: &str) {
    let id = format!("msg-{number}");
    let stream = |event: Value| send(&json!({"type": "stream_event", "event": event}));
    send(&json!({"type": "system", "subtype": "init", "model": "test-claude"}));
    stream(json!({"type": "message_start", "message": {"id": id}}));
    stream(json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}));
    stream(json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": answer}}));
    send(&json!({"type": "assistant", "message": {"id": id, "content": [{"type": "text", "text": answer}]}}));
    send(&json!({"type": "result", "is_error": false, "result": answer}));
}

fn texts(message: &Value) -> Vec<String> {
    let blocks = message["message"]["content"].as_array().into_iter().flatten();
    blocks.map(|block| block["text"].as_str().unwrap_or_default().to_owned()).collect()
}

/// `accepts` takes the prompt hook VCX offers, calls it at each prompt and answers with what it heard; anything else
/// refuses the hook.
pub fn run_hooked(arguments: &[String]) -> ExitCode {
    let accepts = arguments.first().is_some_and(|word| word == "accepts");
    let mut hook = Value::Null;
    for message in messages() {
        if message["type"] == "control_request" {
            let outcome = if accepts { json!({"subtype": "success", "response": {"models": []}}) } else { json!({"subtype": "error", "error": "no hooks"}) };
            let mut response = outcome;
            response["request_id"] = message["request_id"].clone();
            send(&json!({"type": "control_response", "response": response}));
            if accepts {
                hook = message["request"]["hooks"]["UserPromptSubmit"][0]["hookCallbackIds"][0].clone();
            }
        } else if message["type"] == "user" {
            hooked_turn(&message, &hook);
        }
    }
    ExitCode::SUCCESS
}

fn hooked_turn(message: &Value, hook: &Value) {
    let texts = texts(message);
    let mut heard = "None".to_owned();
    if !hook.is_null() {
        send(&json!({"type": "control_request", "request_id": "hook-1", "request": {"subtype": "hook_callback", "callback_id": hook, "input": {"prompt": texts.join("\n")}}}));
        let answer = receive().unwrap_or_default();
        heard = answer["response"]["response"]["hookSpecificOutput"]["additionalContext"].as_str().unwrap_or_default().to_owned();
    }
    let text = [vec!["prompt".to_owned()], texts, vec!["hook".to_owned(), heard]].concat().join(" | ");
    send(&json!({"type": "assistant", "message": {"id": "answer", "role": "assistant", "content": [{"type": "text", "text": text}]}}));
    send(&json!({"type": "result", "subtype": "success", "result": text, "user_message_uuid": message["uuid"], "queued_turn_count": 0}));
}
