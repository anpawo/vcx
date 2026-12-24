//! A turn refused for want of a login the account still has: asking the same agent again fails the same way, so another
//! agent takes the message, then another worker, once each. A worker can lose the keychain for good, and every agent it
//! starts with it: only a worker the app starts afresh finds the login again.

use super::SessionBackend;
use crate::fallback;
use crate::session::Unanswered;
use serde_json::{Value, json};
use std::rc::Rc;

/// A repair that did not hold this long (seconds) is followed by the next one, then by none.
const REPAIR_WINDOW: f64 = 300.0;

/// The last thing tried to get a lost login back, each stronger than the one before.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Repair {
    Agent,
    Worker,
}

impl SessionBackend {
    pub(super) async fn signed_out(self: Rc<Self>, unanswered: Unanswered) {
        let now = fallback::now();
        let label = self.session.borrow().provider_label.clone();
        match self.login_repair.get().filter(|(at, _)| now - at < REPAIR_WINDOW).map(|(_, repair)| repair) {
            None => self.restart_agent_signed_in(&label, unanswered, now).await,
            Some(Repair::Agent) => self.leave_to_a_new_worker(&label, unanswered),
            Some(Repair::Worker) => self.notice_linked(&format!("{label} still says it is logged out after a restart. Log in again, then send your message again."), None),
        }
    }

    /// Starting the agent checks the account's login first. A worker that finds none cannot tell a lost keychain from a
    /// real logout, so a new worker decides: it answers, or says to sign in and puts the message back in the composer.
    async fn restart_agent_signed_in(self: Rc<Self>, label: &str, unanswered: Unanswered, now: f64) {
        let thread = self.session.borrow().thread_id.clone();
        if self.activate(&self.current_account(), thread, None).await.is_err() {
            self.leave_to_a_new_worker(label, unanswered);
            return;
        }
        self.login_repair.set(Some((now, Repair::Agent)));
        self.refresh_catalog().await;
        self.notice_linked(&format!("{label} had lost its login, which still works. Restarted it, context kept, and sent your message again."), None);
        self.send_unanswered(unanswered).await;
    }

    /// The message goes with the checkpoint; the window, finding its worker gone, starts another on it.
    fn leave_to_a_new_worker(self: &Rc<Self>, label: &str, unanswered: Unanswered) {
        *self.unanswered.borrow_mut() = Some(unanswered);
        if let Err(error) = self.save_checkpoint() {
            self.unanswered.borrow_mut().take();
            self.notice_linked(&format!("{label} is still logged out, and VCX could not restart this window: {error}"), None);
            return;
        }
        self.config.leave.notify_one();
    }

    /// The message a worker that left over a lost login had in hand, taken from its checkpoint.
    pub(super) fn left_unanswered(&self) -> Option<Unanswered> {
        let left = self.recovery.borrow().as_ref()?.get("unanswered").cloned()?;
        let unanswered = serde_json::from_value(left).ok()?;
        self.login_repair.set(Some((fallback::now(), Repair::Worker)));
        Some(unanswered)
    }

    /// Sent again, or put back in the composer when no agent opened or a newer message is already running.
    pub(super) async fn send_unanswered(self: Rc<Self>, unanswered: Unanswered) {
        if self.closed.get() {
            return;
        }
        let Unanswered { text, images, retry } = unanswered;
        let free = {
            let session = self.session.borrow();
            session.ready && !session.busy
        };
        if free {
            let _ = Rc::clone(&self).send(&text, &images, None, None, retry).await;
            return;
        }
        if retry {
            self.session.borrow_mut().put_back(&text, &images);
            self.schedule();
        }
    }

    pub(super) fn unanswered_state(&self) -> Option<Value> {
        self.unanswered.borrow().as_ref().map(|unanswered| json!(unanswered))
    }
}
