//! A turn that ends on `✓ Done:` while a Session task is still to do is sent back once, so the agent checks its tasks
//! before VCX takes the session for finished (20/12: "vcx harness should never send all done when tasks are still to
//! be done"). So is one that ends on `⟶ Waiting:` while tasks beyond the one it waits on are open (28/12), and
//! a Next that resembles finished work. A match asks for verification and never changes task status by itself.

use super::todos::Unsettled;
use super::{Session, new_id, text};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::Path;
use vcx_agents::hooks::Fed;
use vcx_config::name::meaningful;
use vcx_model::{item, markdown};
use vcx_todos::Project;

/// The endings checked, each with the most open tasks it may leave: a wait is usually one open task itself.
const ENDINGS: [(&str, usize); 2] = [("✓ Done:", 0), ("⟶ Waiting:", 1)];
pub(super) const TASKS_FENCE: &str = "```session-tasks";
const TODO: &str = "todo";
const REMOVED: &str = "removed";
const PAIR: usize = 2;
const MIN_SHARED_WORDS: usize = 3;
const MIN_WORD_LENGTH: usize = 4;
const RECHECK: &str = "VCX check: your Next resembles work marked done. Run `vcx --tasks self` and check open tasks \
    against the project's DONE.md, recent changes and actual results, including work from other sessions. Similar wording \
    is only a clue. Mark only verified completions done using existing session-tasks ids. Keep scheduled work open until \
    it runs. Start no new work, repeat no draft, and give the corrected ending. Keep the same Next if it is still needed.";
/// Set on the prompt whose turn was sent back: a second Done is left as it is, so the check never loops.
pub(super) const CHECKED: &str = "doneChecked";
/// The event the check is listed under among the turn's hooks.
const HOOK_EVENT: &str = "Stop";

impl Session {
    /// Combine the checks so the answer is sent back at most once per prompt.
    pub(super) fn done_check(&mut self, unsettled: &[Unsettled]) -> Option<String> {
        let answer = self.rows.last().filter(|row| row.kind == "assistant")?.items.last()?;
        let answer = self.items.get(answer).filter(|item| text(item, "type") == Some("agentMessage"))?;
        let body = text(answer, "text").unwrap_or_default();
        let ending = ENDINGS.into_iter().find(|(ending, _)| body.lines().any(|line| line.trim_start().starts_with(ending)));
        let question = self.rows.iter().rev().find(|row| row.kind == "user")?.items.first()?.clone();
        if self.items.get(&question)?.get(CHECKED) == Some(&Value::Bool(true)) {
            return None;
        }
        let (open, done) = self.task_titles();
        let early = ending.filter(|(_, allowed)| open.len() > *allowed).map(|(ending, _)| check_prompt(ending, &open));
        let repeated = (markdown::ending(body) == Some("next") && repeated_next(body, &done, &self.cwd)).then(|| RECHECK.to_owned());
        let left = (!unsettled.is_empty()).then(|| todo_prompt(unsettled));
        let prompt = early.into_iter().chain(repeated).chain(left).collect::<Vec<_>>().join("\n\n");
        if prompt.is_empty() {
            return None;
        }
        unsettled.iter().for_each(|todo| self.told(todo));
        let mut item = self.items.get(&question)?.clone();
        item.insert(CHECKED.into(), json!(true));
        self.set_item(&question, item);
        self.pending_hooks.push(Fed { event: HOOK_EVENT.into(), tool: None, text: prompt.clone() });
        self.place_hooks();
        Some(prompt)
    }

    /// Open and completed titles, folded over every answer as the Tasks panel folds them.
    fn task_titles(&self) -> (Vec<String>, Vec<String>) {
        let mut tasks: Vec<(String, String, String)> = Vec::new();
        let answers = self.rows.iter().flat_map(|row| &row.items).filter_map(|id| self.items.get(id));
        for item in answers.filter(|item| text(item, "type") == Some("agentMessage")) {
            let body = text(item, "text").unwrap_or_default();
            if !body.contains(TASKS_FENCE) {
                continue;
            }
            let source = text(item, "linkedSource").unwrap_or_default();
            let mut updates = markdown::answer(body).1.unwrap_or_default();
            item::settle_tasks(item, &mut updates);
            for update in updates {
                let key = format!("{source}:{}", update["id"].as_str().unwrap_or_default());
                tasks.retain(|(id, ..)| *id != key);
                let status = update["status"].as_str().unwrap_or_default();
                if status != REMOVED {
                    tasks.push((key, update["title"].as_str().unwrap_or_default().to_owned(), status.to_owned()));
                }
            }
        }
        let (mut open, mut done) = (Vec::new(), Vec::new());
        for (_, title, status) in tasks {
            if status == TODO {
                open.push(title);
            } else {
                done.push(title);
            }
        }
        (open, done)
    }

    /// The turn/start that sends the check, under the prompt it checks; no row of its own, like a hook's text.
    pub fn start_check(&mut self, prompt: &str) -> Option<Value> {
        let thread = self.thread_id.clone().filter(|_| self.ready && !self.busy && !self.changing)?;
        let id = new_id();
        self.seen.insert(id.clone());
        self.busy = true;
        self.active_actions.clear();
        self.status = "Checking the tasks…".into();
        let mut params = json!({"threadId": thread, "input": [{"type": "text", "text": prompt}], "clientUserMessageId": id, "cwd": self.cwd});
        if let Some(effort) = &self.effort {
            params["effort"] = json!(effort);
        }
        Some(params)
    }
}

fn repeated_next(body: &str, done: &[String], cwd: &str) -> bool {
    let line = body.trim_end().lines().next_back().unwrap_or_default();
    let question = line.trim_start().trim_start_matches("⟶ Next:").to_lowercase();
    let project = Project::of(Path::new(cwd));
    let name = project.as_ref().map_or("", |project| project.name.as_str());
    let matches = task_matcher(&question, name);
    done.iter().any(|title| matches(title)) || project.as_ref().is_some_and(|project| project.any_completed(matches))
}

fn task_matcher<'a>(question: &'a str, project: &str) -> impl Fn(&str) -> bool + 'a {
    let split = |ch: char| !ch.is_alphanumeric();
    let asked: Vec<_> = question.split(split).filter(|word| !word.is_empty()).collect();
    let name = project.to_lowercase();
    let project_words: HashSet<_> = name.split(split).collect();
    let keywords: HashSet<_> = asked.iter().copied().filter(|word| !project_words.contains(word) && meaningful(word).next().is_some()).collect();
    move |title: &str| {
        let title = title.to_lowercase();
        let words: Vec<_> = title.split(split).filter(|word| !word.is_empty()).collect();
        if words.len() >= PAIR && words.iter().any(|word| keywords.contains(word)) && asked.windows(words.len()).any(|part| part == words) {
            return true;
        }
        // A reworded task needs both a shared phrase and another distinct word.
        let shared: HashSet<_> = words.iter().copied().filter(|word| word.chars().count() >= MIN_WORD_LENGTH && keywords.contains(word)).collect();
        shared.len() >= MIN_SHARED_WORDS && words.windows(PAIR).any(|pair| {
            pair.iter().all(|word| shared.contains(word)) && asked.windows(PAIR).any(|part| part == pair)
        })
    }
}

fn check_prompt(ending: &str, open: &[String]) -> String {
    let titles = open.iter().map(|title| format!("\"{title}\"")).collect::<Vec<_>>().join(", ");
    format!(
        "VCX check: your answer ended on {ending} while these Session tasks are still to do: {titles}. Run `vcx --tasks \
         self`. Check DONE.md and actual results across sessions. Mark verified work done and obsolete tasks removed in a session-tasks \
         block; start no new work for this check. Then write your answer's ending again, without repeating \
         any draft block: ✓ Done: only once no task is left to do, ⟶ Waiting: only when every task left depends on that \
         wait, otherwise ⟶ Next: developing one that can start now."
    )
}

fn todo_prompt(unsettled: &[Unsettled]) -> String {
    let reasons = unsettled.iter().map(|todo| todo.why.as_str()).collect::<Vec<_>>().join("; ");
    format!(
        "VCX check: a finished todo could not be moved from the project's TODO.md to DONE.md: {reasons}. Read TODO.md: \
         tick the finished line `- [x] ` there, or send its task again as done with `todo` set to that line's opening \
         words, copied exactly. If no line stands for it, change nothing. Then write your answer's ending again, \
         without repeating any draft block."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proposal(status: &str, ending: &str) -> Session {
        let mut session = Session::new("/tmp", "/tmp/state");
        let task = json!([{"id":"camera","title":"Fix camera focus check","status":status}]);
        let answer = format!("```session-tasks\n{task}\n```\n\n{ending}");
        session.show(json!({"id":"q","type":"userMessage","content":[]}).as_object().unwrap());
        session.show(json!({"id":"a","type":"agentMessage","text":answer}).as_object().unwrap());
        session
    }

    #[test]
    fn checks_a_repeated_next_once_without_reopening_finished_work() {
        let mut session = proposal("done", "⟶ Next: Shall I fix the camera focus check?");

        let first = session.done_check(&[]);
        let second = session.done_check(&[]);

        assert_eq!(first.as_deref(), Some(RECHECK));
        assert_eq!(second, None);
        assert!(session.task_titles().0.is_empty());
    }

    #[test]
    fn leaves_open_tasks_and_unrelated_follow_ups_alone() {
        assert!(proposal("todo", "⟶ Next: Fix camera focus check?").done_check(&[]).is_none());
        assert!(proposal("done", "⟶ Next: Show camera focus settings?").done_check(&[]).is_none());
        assert!(proposal("done", "Fix camera focus check?\n⟶ Next: Ship it?").done_check(&[]).is_none());
    }

    #[test]
    fn ignores_the_project_name_and_filler_words_when_comparing_tasks() {
        let matches = task_matcher("shall i check which parts can ship with photo desk?", "Photo-desk");

        assert!(!matches("Photo Desk"));
        assert!(!matches("Release Photo-Desk with the installer"));
        assert!(!matches("Describe which features Photo Desk includes"));
        assert!(!matches("Show which parts of the order ship first"));
        assert!(matches("Check which parts can ship with Photo Desk"));
    }

    #[test]
    fn recognises_the_camera_fix_even_when_the_finished_todo_was_worded_differently() {
        let done = ["Restore the camera focus after the window moves off centre".into()];
        let question = "⟶ Next: Shall I fix the camera focus check when the window opens off-centre?";

        assert!(repeated_next(question, &done, "/tmp"));
    }
}
