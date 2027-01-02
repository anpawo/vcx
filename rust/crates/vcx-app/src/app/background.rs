//! The app's side of background sessions (`crate::background`): sent from a window or started from a prompt, kept across
//! launches and updates, listed in the window they report to, reported once all have stopped, opened in a window by a click.
//! A live one sits with the linked sessions, with no host.

use super::{App, AppEvent, Saved, linked::Linked};
use crate::background::{self, Background, Card, Outcome, State};
use crate::{banner, progress, requests, tasks};
use serde_json::{Value, json};
use std::time::Instant;
use tao::event_loop::EventLoopWindowTarget;
use vcx_shell::pane::PaneEvent;
use vcx_shell::session::{Message, Output};

impl App {
    /// Takes window `source` away and leaves its session running in the background.
    pub(crate) fn send_to_background(&mut self, source: u64, report_to: Option<u64>) -> Result<Value, String> {
        if report_to == Some(source) {
            return Err("A session cannot report to itself.".into());
        }
        let own = self.windows[&source].session_id.clone();
        if self.background_cards().iter().any(|card| card.report_to.as_ref() == Some(&own)) {
            return Err("Background sessions report to this window: it stays open.".into());
        }
        if self.windows[&source].summary.as_ref().is_some_and(|summary| summary.state == "fresh") {
            return Err("Nothing was asked in this window yet.".into());
        }
        let report_to = report_to.map(|key| self.windows[&key].session_id.clone());
        let id = self.take_window(source, |entry| entry.background = Some(Background { report_to, ..Background::default() }))?;
        self.closed_all |= self.windows.is_empty();
        self.show_background();
        Ok(json!({"sessionId": id}))
    }

    pub(crate) fn start_background(&mut self, report_to: Option<u64>, cwd: &str, prompt: &str) -> Result<Value, String> {
        let report_to = report_to.map(|key| self.windows[&key].session_id.clone());
        let id = self.start_windowless(cwd, prompt, |entry| entry.background = Some(Background { report_to, ..Background::default() }))?;
        self.show_background();
        Ok(json!({"sessionId": id}))
    }

    /// A background session of the last run, or of a build that could not start: running again, or listed as it ended.
    pub(super) fn restore_background(&mut self, entry: Saved) {
        if entry.background.as_ref().is_some_and(|background| background.outcome.is_some()) {
            self.settled.push(entry);
        } else {
            self.restore_linked(entry);
        }
    }

    pub(super) fn background_event(&mut self, key: u64, event: PaneEvent) {
        let now = Instant::now();
        let Some(link) = self.linked.get_mut(&key) else { return };
        let PaneEvent::Session(event) = event else { return };
        match event {
            Output::Active => link.watch.moved(now),
            Output::Link(state) => link.watch.link(state, now),
            Output::Summary(summary) => {
                link.watch.summary(link.summary.as_ref(), &summary, now);
                let before = link.entry.clone();
                link.learn(&summary);
                link.summary = Some(summary);
                if link.entry != before {
                    self.save_now();
                }
                requests::deliver_queue(self);
            }
            Output::Linked(output) => link.output = output,
            Output::WorkerGone if !link.ending => self.restart_background(key),
            Output::Ended(None) => self.settle(key, None),
            Output::Ended(Some(problem)) => {
                eprintln!("vcx-rust: a finished background session stays open: {problem}");
                (link.ending, link.kept) = (false, true);
            }
            Output::Closed(_) if self.successor.is_some() => self.moved_to_successor(key),
            // Another frontend shows it now.
            Output::Closed(_) => {
                if let Some(link) = self.linked.remove(&key) {
                    link.handle.release();
                }
                self.save_now();
            }
            _ => {}
        }
    }

    fn restart_background(&mut self, key: u64) {
        let Some(link) = self.linked.get_mut(&key) else { return };
        let busy = link.summary.as_ref().is_some_and(|summary| summary.busy);
        let resumable = link.entry.record_id.is_some() || link.entry.opening_prompt.is_some();
        if link.watch.worker_gone(busy, resumable) {
            self.revive_linked(key);
        }
    }

    /// Nothing of it runs any more: it stays listed with how it ended.
    fn settle(&mut self, key: u64, problem: Option<String>) {
        let Some(link) = self.linked.remove(&key) else { return };
        let (since, reply) = (link.since(), link.reply());
        let Linked { mut entry, handle, .. } = link;
        handle.release();
        if let Some(background) = &mut entry.background {
            background.outcome = Some(Outcome { problem, reply, at: since });
        }
        if !told_of_its_end(&entry) {
            self.settled.push(entry);
        }
        self.save_now();
    }

    fn judged(&self, link: &Linked, now: Instant) -> (State, Option<String>) {
        let queued = self.queue.iter().any(|queued| queued.session_id == link.entry.session_id);
        link.watch.judge(link.summary.as_ref(), queued, now)
    }

    pub(crate) fn background_cards(&self) -> Vec<Card> {
        let now = Instant::now();
        let card = |entry: &Saved, state, reason, reply, since| Card {
            id: entry.session_id.clone(), name: entry.detached.clone().unwrap_or_default(), cwd: entry.cwd.clone(), record: entry.record_id.clone(),
            report_to: entry.background.as_ref().and_then(|background| background.report_to.clone()),
            reported: entry.background.as_ref().is_some_and(|background| background.reported), state, reason, reply, since,
        };
        let live = self.linked.values().filter(|link| link.entry.background.is_some()).map(|link| {
            let (state, reason) = self.judged(link, now);
            card(&link.entry, state, reason, link.reply(), link.since())
        });
        let settled = self.settled.iter().filter_map(|entry| {
            let outcome = entry.background.as_ref()?.outcome.as_ref()?;
            let state = if outcome.problem.is_some() { State::Crashed } else { State::Done };
            Some(card(entry, state, outcome.problem.clone(), outcome.reply.clone(), outcome.at))
        });
        live.chain(settled).collect()
    }

    pub(super) fn background_runs(&self) -> bool {
        self.background_cards().iter().any(|card| card.state.runs())
    }

    /// Each tick: frees the worker of each finished session, reports each group that has stopped, and shows the list.
    pub(super) fn follow_background(&mut self) {
        let now = Instant::now();
        let keys: Vec<u64> = self.linked.iter().filter(|(_, link)| link.entry.background.is_some()).map(|(&key, _)| key).collect();
        for key in keys {
            let (state, _) = self.judged(&self.linked[&key], now);
            let dead = self.linked[&key].watch.dead(now).map(str::to_owned);
            if dead.is_some() {
                self.settle(key, dead);
                continue;
            }
            let Some(link) = self.linked.get_mut(&key) else { continue };
            let name = link.summary.as_ref().filter(|summary| summary.state != "fresh").map(tasks::name);
            let renamed = name.is_some() && link.entry.detached != name;
            if renamed {
                link.entry.detached = name;
            }
            let resumed = state.runs() && link.entry.background.as_mut().is_some_and(|background| std::mem::take(&mut background.reported));
            // With no record its worker is all there is of it.
            let ends = state == State::Done && !link.ending && !link.kept && link.entry.record_id.is_some() && link.summary.as_ref().is_some_and(|summary| !summary.draft);
            if ends {
                link.ending = true;
                link.handle.send(Message::End);
            }
            if renamed || resumed {
                self.save_now();
            }
        }
        self.report_background();
        self.show_background();
    }

    /// Tells each session that sent others to the background how they ended, once none of them runs and its own turn is
    /// over: mid-turn, it may still be sending the next one.
    fn report_background(&mut self) {
        let cards = self.background_cards();
        let mut hosts: Vec<String> = cards.iter().filter_map(|card| card.report_to.clone()).collect();
        hosts.sort_unstable();
        hosts.dedup();
        for host in hosts {
            let group: Vec<&Card> = cards.iter().filter(|card| card.report_to.as_ref() == Some(&host)).collect();
            let unreported: Vec<Card> = group.iter().filter(|card| !card.reported).map(|card| (*card).clone()).collect();
            let free = |win: &&super::Win| win.session_id == host && win.summary.as_ref().is_some_and(|summary| summary.idle && !summary.deciding);
            let Some(win) = self.windows.values().find(free) else { continue };
            if unreported.is_empty() || group.iter().any(|card| card.state.runs()) {
                continue;
            }
            win.pane.tell(requests::queued_message(&background::report(&unreported)));
            for entry in self.linked.values_mut().map(|link| &mut link.entry).chain(&mut self.settled) {
                if let Some(background) = entry.background.as_mut().filter(|background| background.report_to.as_ref() == Some(&host)) {
                    background.reported = true;
                }
            }
            // One that finished has nothing left to show; one that crashed stays until he clears it.
            self.settled.retain(|entry| !told_of_its_end(entry));
            self.save_now();
        }
    }

    /// Gives each page the sessions that report to it, with the other apps' of an update under way.
    pub(super) fn show_background(&mut self) {
        let mut sessions: Vec<Value> = self.background_cards().iter().map(Card::to_json).collect();
        for (record, _) in self.peers() {
            for session in record["background"].as_array().into_iter().flatten() {
                if !sessions.iter().any(|own| own["sessionId"] == session["sessionId"]) {
                    sessions.push(session.clone());
                }
            }
        }
        let mut changed = false;
        for win in self.windows.values_mut() {
            let own: Vec<&Value> = sessions.iter().filter(|session| session["reportTo"] == win.session_id.as_str()).collect();
            let message = json!({"type": "background", "sessions": own});
            if win.background_shown != message {
                win.pane.to_page(&message);
                win.background_shown = message;
                changed = true;
            }
        }
        if changed {
            self.schedule_publish();
        }
    }

    pub(super) fn has_background(&self, id: &str) -> bool {
        self.linked.values().map(|link| &link.entry).chain(&self.settled).any(|entry| entry.background.is_some() && entry.session_id.eq_ignore_ascii_case(id))
    }

    /// The background session `native:<record>` or a window id names.
    pub(super) fn background_named(&self, shows: impl Fn(&Saved) -> bool) -> Option<String> {
        self.linked.values().map(|link| &link.entry).chain(&self.settled).find(|entry| entry.background.is_some() && shows(entry)).map(|entry| entry.session_id.clone())
    }

    /// Opens a background session in a window, where it goes on as any other: on its worker, or from its record.
    pub(super) fn open_background(&mut self, target: &EventLoopWindowTarget<AppEvent>, id: &str) {
        let same = |entry: &Saved| entry.session_id.eq_ignore_ascii_case(id);
        if let Some(key) = self.linked.iter().find(|(_, link)| same(&link.entry) && !link.ending).map(|(&key, _)| key) {
            self.detach_link(key);
        } else if let Some(at) = self.settled.iter().position(|entry| same(entry) && entry.record_id.is_some()) {
            let entry = self.settled.remove(at);
            self.detached.push(entry);
        } else {
            return;
        }
        self.attach(target, id);
        self.show_background();
    }

    /// Takes the stopped ones `host` was told of off its list. A crashed one whose worker still runs stays in the task bar.
    pub(super) fn clear_background(&mut self, host: &str) {
        let now = Instant::now();
        let told = |entry: &Saved| entry.background.as_ref().is_some_and(|background| background.reported && background.reports_to(host));
        self.settled.retain(|entry| !told(entry));
        let crashed: Vec<u64> = self.linked.iter().filter(|(_, link)| told(&link.entry) && self.judged(link, now).0 == State::Crashed).map(|(&key, _)| key).collect();
        for key in crashed {
            self.detach_link(key);
        }
        self.save_now();
        self.show_background();
    }

    /// `host` is over and no window lists its background sessions any more: each gets a card of its own in the task bar.
    pub(super) fn release_background_of(&mut self, host: &str) {
        let ours = |entry: &Saved| entry.background.as_ref().is_some_and(|background| background.reports_to(host));
        let live: Vec<u64> = self.linked.iter().filter(|(_, link)| ours(&link.entry)).map(|(&key, _)| key).collect();
        for key in live {
            self.linked.get_mut(&key).expect("just listed").entry.background = None;
            self.detach_link(key);
        }
        let (released, kept): (Vec<Saved>, Vec<Saved>) = std::mem::take(&mut self.settled).into_iter().partition(ours);
        self.settled = kept;
        self.detached.extend(released.into_iter().filter(|entry| entry.record_id.is_some()).map(|entry| Saved { background: None, ..entry }));
    }

    /// The background sessions' states as `follow_states` reads a window's: id and Fleet's word.
    pub(super) fn background_states(&self) -> Vec<(String, &'static str)> {
        self.background_cards().into_iter().map(|card| (card.id, match card.state {
            State::Asking => "waiting",
            State::Done | State::Crashed | State::Silent => "ready",
            State::Starting | State::Working | State::Restarting | State::Awaiting => "working",
        })).collect()
    }

    pub(super) fn show_background_banners(&self, asking: &[String]) {
        for card in self.background_cards().iter().filter(|card| asking.contains(&card.id)) {
            banner::show(&card.id, &tasks::project_name(&card.cwd), &card.name);
        }
    }
}

/// It finished and the session that sent it knows.
fn told_of_its_end(entry: &Saved) -> bool {
    entry.background.as_ref().is_some_and(|background| background.reported && background.outcome.as_ref().is_some_and(|outcome| outcome.problem.is_none()))
}

impl Linked {
    /// Its final reply so far.
    fn reply(&self) -> String {
        self.output.answer.as_ref().filter(|_| self.summary.as_ref().is_some_and(|summary| summary.answered)).map(|(_, text)| text.clone()).unwrap_or_default()
    }

    /// When it last moved, in epoch seconds.
    fn since(&self) -> f64 {
        progress::now() - self.watch.since_moved(Instant::now()).as_secs_f64()
    }
}
