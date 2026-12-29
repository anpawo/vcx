//! The todos of the project's `TODO.md` and the Session tasks that name one (`todo`, the line's opening words) finish
//! together: a task marked done moves its line to `DONE.md`, and a line ticked in the file or in the Todos panel, which
//! moves too, marks its task done. Read when the agent touches the file or sends tasks, at each turn's end and with
//! every refresh. A linked session's tasks are left to its own worker.

use super::done_check::TASKS_FENCE;
use super::{Object, Session, text};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::Path;
use vcx_model::item::TODOS_DONE;
use vcx_model::markdown;
use vcx_todos::{Project, Standing};

const TODO_FILE: &str = "todo.md";

/// A task that names a todo, as the last answer to list it has it.
struct Link {
    item: String,
    task: String,
    opening: String,
    done: bool,
}

/// A todo a done task names that could not be moved, and why.
pub(super) struct Unsettled {
    link: Option<Link>,
    pub why: String,
}

impl Session {
    /// Whether a task ended with its todo.
    pub fn settle_todos(&mut self) -> bool {
        let count = |session: &Self| session.items.values().filter_map(|item| item.get(TODOS_DONE)?.as_array()).map(Vec::len).sum::<usize>();
        let before = count(self);
        self.unsettled_todos();
        count(self) > before
    }

    /// Settles the todos; those that stay for the agent to look at.
    pub(super) fn unsettled_todos(&mut self) -> Vec<Unsettled> {
        let Some(project) = Project::of(Path::new(&self.cwd)) else { return Vec::new() };
        let mut unsettled = Vec::new();
        if let Err(why) = project.sweep() {
            unsettled.push(Unsettled { link: None, why });
        }
        for link in self.todo_links() {
            let standing = if link.done { project.finish(&link.opening) } else { Ok(project.standing(&link.opening)) };
            match standing {
                Ok(Standing::Done) => self.settle(&link),
                Ok(Standing::Unclear) if link.done => {
                    let why = format!("no single open line starts with \"{}\"", link.opening);
                    unsettled.push(Unsettled { link: Some(link), why });
                }
                Ok(_) => {}
                Err(why) => unsettled.push(Unsettled { link: Some(link), why }),
            }
        }
        unsettled
    }

    /// The agent was told of it once: not looked at again.
    pub(super) fn told(&mut self, unsettled: &Unsettled) {
        if let Some(link) = &unsettled.link {
            self.settle(link);
        }
    }

    /// Whether this finished item can have ticked a todo or named one.
    pub(super) fn touches_todos(item: &Object) -> bool {
        match text(item, "type") {
            Some("agentMessage") => text(item, "text").is_some_and(|body| body.contains(TASKS_FENCE)),
            Some("commandExecution") => text(item, "command").is_some_and(|command| command.to_lowercase().contains(TODO_FILE)),
            Some("fileChange") => item.get("changes").and_then(Value::as_array).into_iter().flatten()
                .any(|change| change["path"].as_str().is_some_and(|path| path.to_lowercase().ends_with(TODO_FILE))),
            _ => false,
        }
    }

    /// The links still to settle. An update that leaves `todo` out keeps the one before it, but a settled link is over:
    /// the same words written in `TODO.md` again are another todo.
    fn todo_links(&self) -> Vec<Link> {
        let mut links: Vec<Link> = Vec::new();
        let answers = self.rows.iter().flat_map(|row| &row.items).filter_map(|id| Some((id, self.items.get(id)?)));
        for (id, item) in answers.filter(|(_, item)| text(item, "type") == Some("agentMessage") && !item.contains_key("linkedSource")) {
            let body = text(item, "text").unwrap_or_default();
            if !body.contains(TASKS_FENCE) {
                continue;
            }
            let settled: HashSet<&str> = item.get(TODOS_DONE).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
            for update in markdown::answer(body).1.unwrap_or_default() {
                let task = update["id"].as_str().unwrap_or_default().to_owned();
                let before = links.iter().position(|link| link.task == task).map(|at| links.remove(at).opening);
                let opening = update["todo"].as_str().map(str::to_owned).or(before);
                if let Some(opening) = opening.filter(|_| update["status"] != "removed" && !settled.contains(task.as_str())) {
                    links.push(Link { item: id.clone(), task, opening, done: update["status"] == "done" });
                }
            }
        }
        links
    }

    fn settle(&mut self, link: &Link) {
        let Some(mut item) = self.items.get(&link.item).cloned() else { return };
        if let Some(settled) = item.entry(TODOS_DONE).or_insert_with(|| json!([])).as_array_mut() {
            settled.push(json!(link.task));
        }
        self.set_item(&link.item, item);
    }
}
