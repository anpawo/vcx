//! The Todos panel (`todos.js`): the open items of the window project's `TODO.md` (`vcx_todos`), a new one added from
//! it, and one ticked there, which moves to `DONE.md`.
//!
//! The page posts `todos {cwd}`, `todoAdd {cwd, text}` and `todoDone {cwd, line, text}`; it hears back `todos {project,
//! file, items: [{id, text, line}], done, error}`: `id` is the item's line number, `text` its description, `line` its
//! whole text, `done` the text just ticked, and `project` null outside his projects.

use crate::outbox::Emit;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::thread;
use vcx_todos::Project;

/// Serves the three off the main thread; `cwd` is the window's folder when the page sends none.
pub fn handle(message: Value, cwd: PathBuf, emit: Emit) {
    thread::spawn(move || {
        let cwd = message["cwd"].as_str().filter(|cwd| !cwd.is_empty()).map_or(cwd, PathBuf::from);
        let Some(project) = Project::of(&cwd) else { return emit(json!({"type": "todos", "project": null, "items": []})) };
        let text = message["text"].as_str().unwrap_or_default();
        let changed = match message["type"].as_str() {
            Some("todoAdd") => {
                let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if text.is_empty() { Ok(()) } else { project.add(&text) }
            }
            Some("todoDone") => project.tick(message["line"].as_u64().unwrap_or_default() as usize, text),
            _ => Ok(()),
        };
        let done = (message["type"] == "todoDone" && changed.is_ok()).then_some(text);
        let items: Vec<Value> = project.open().into_iter().map(|todo| json!({"id": todo.line, "text": todo.description, "line": todo.text})).collect();
        emit(json!({"type": "todos", "project": project.name, "file": project.file, "items": items, "done": done, "error": changed.err()}));
    });
}
