//! The folder the session works in, which its agent picks with a lone `cd`, and its repository in the footer.

use super::{Effect, Object, Session, text};
use crate::{project, repository};
use serde_json::Value;
use vcx_agents::directory::shell_directory;

impl Session {
    pub(super) fn note_edits(&mut self, item: &Object) {
        match text(item, "type") {
            Some("commandExecution") => self.turn_edits.extend(text(item, "command").and_then(repository::edited_path)),
            Some("fileChange") => {
                let changes = item.get("changes").and_then(Value::as_array).into_iter().flatten();
                self.turn_edits.extend(changes.filter_map(|change| change.get("path").and_then(Value::as_str)).map(str::to_owned));
            }
            _ => {}
        }
    }

    /// The text of each prompt sent, in order.
    pub fn sent_prompts(&self) -> Vec<String> {
        let prompts = self.rows.iter().filter(|row| row.kind == "user").flat_map(|row| row.items.iter()).filter_map(|id| self.items.get(id));
        let text = |item: &Object| item.get("content").and_then(Value::as_array).into_iter().flatten().filter_map(|piece| piece.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n");
        prompts.map(text).filter(|prompt| !prompt.is_empty()).collect()
    }

    /// The session works in `directory`, whose repository is read again.
    pub fn move_directory(&mut self, directory: &str) -> Effect {
        self.cwd = directory.to_owned();
        self.clear_repository();
        Effect::RefreshRepository
    }

    /// A finished lone `cd` of the agent moves the session, whichever prompt it answers.
    pub(super) fn followed_cd(&mut self, item: &Object) -> Option<Effect> {
        if text(item, "type") != Some("commandExecution") {
            return None;
        }
        let added = project::added_directories(&vcx_config::homes::home_directory());
        let directory = shell_directory(item, &self.cwd, &self.conversation_directory, &added).filter(|directory| *directory != self.cwd)?;
        Some(self.move_directory(&directory))
    }

    /// The footer is read again when the turn's last edit is in another folder than the one before.
    pub(super) fn edited_elsewhere(&mut self) -> Option<Effect> {
        let path = std::mem::take(&mut self.turn_edits).pop()?;
        let folder = std::path::Path::new(&path).parent().map_or_else(String::new, |folder| folder.to_string_lossy().into_owned());
        (self.edited_folder.as_ref() != Some(&folder)).then(|| {
            self.edited_folder = Some(folder);
            Effect::RefreshRepository
        })
    }

    pub fn apply_repository(&mut self, footer: &repository::Footer) {
        self.repository_directory = footer.directory.clone();
        self.repository = footer.repository.clone();
        self.branch = footer.branch.clone();
        self.repository_status = footer.status.clone();
        self.repository_changes = footer.changes.clone();
    }

    /// A moved session shows no repository until its new folder is read.
    pub fn clear_repository(&mut self) {
        self.repository_directory = None;
        self.branch.clear();
        self.repository_status.clear();
        self.repository_changes.clear();
        self.pull_request.clear();
    }
}
