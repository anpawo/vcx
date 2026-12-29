//! A window behind another comes up once its page has drawn itself as it now stands: it stopped drawing while covered
//! (`resting`), so brought up at once it showed its side bar as it was then, and shifted as the page caught up.

use super::{App, AppEvent};
use crate::{occlusion, placement, quota};
use serde_json::json;
use std::time::{Duration, Instant};
use vcx_shell::pane::Note;

/// How long a click waits for the page: past it the window comes up as it is, since a late window is worse than a shift.
const RAISE_WAIT: Duration = Duration::from_millis(200);

impl App {
    /// Brings window `key` up, drawn first when it stands behind another on this desktop.
    pub(super) fn raise(&mut self, key: u64) {
        self.rising = None;
        self.wake(key);
        let Some(win) = self.windows.get(&key) else { return };
        // macOS draws nothing of a window it does not see (minimised, on another desktop): waiting would be for nothing.
        let draws = !self.windowless && !win.window.is_focused() && placement::ns_window(&win.window).is_some_and(|window| window.isVisible() && !window.isMiniaturized() && occlusion::seen(window));
        if !draws {
            return self.come_up(key);
        }
        self.freshen(key);
        if let Some(win) = self.windows.get(&key) {
            win.pane.to_page(&json!({"type": "raise"}));
        }
        self.rising = Some((key, Instant::now()));
        self.after(RAISE_WAIT, AppEvent::RaiseDue(key));
    }

    /// The page of window `key` is drawn, or had its time.
    pub(super) fn raise_ready(&mut self, key: u64) {
        if let Some((_, since)) = self.rising.take_if(|(rising, _)| *rising == key) {
            self.raises.push(since.elapsed());
            self.come_up(key);
        }
    }

    /// The side bar's figures as last read for any window: a covered page asks for none.
    fn freshen(&mut self, key: u64) {
        self.noted(key, Note::Settings);
        let Some(win) = self.windows.get(&key) else { return };
        if let Some((_, message)) = &self.quota {
            win.pane.to_page(&quota::for_window(message, win.summary.as_ref().and_then(|summary| summary.account.as_ref())));
        }
        if !self.machine_levels.is_null() {
            win.pane.to_page(&self.machine_levels);
        }
    }

    fn come_up(&mut self, key: u64) {
        let Some(win) = self.windows.get(&key) else { return };
        if !self.windowless {
            win.window.set_minimized(false);
            win.window.set_visible(true);
            win.window.set_focus();
        }
        self.focused = Some(key);
        self.schedule_publish();
    }
}
