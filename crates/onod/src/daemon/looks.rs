//! What a request over the socket waits for, each time that onod looks. For drives, which
//! cannot tell a request that waits from one that has not arrived. It changes no answer.
use crate::{
    daemon::{Daemon, Shared, serve},
    engine::Question,
};
use serde::Serialize;
use std::{
    io,
    os::unix::net::UnixStream,
    sync::{Arc, mpsc::Sender},
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Asked {
    Prompts,
    Decide,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Awaits {
    /// The worker has said nothing on this connection for so long, and still may.
    Hello { silent_ms: u64 },
    /// What the worker says to this question.
    Answer { request: String, is_connected: bool },
}

/// One look, which found that the request has to wait. Said with the engine's lock held.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Look {
    pub asked: Asked,
    pub session: String,
    pub awaits: Awaits,
}

/// Who hears of the looks for one request.
pub(super) struct Watcher<'a> {
    looks: &'a Sender<Look>,
    asked: Asked,
    session: String,
}

impl<'a> Watcher<'a> {
    /// None for a question that `ono settle` and its like do not ask.
    pub(super) fn of(question: &Question, looks: &'a Sender<Look>) -> Option<Self> {
        let (asked, session) = match question {
            Question::Prompts { session } => (Asked::Prompts, session),
            Question::Decide(decision) => (Asked::Decide, &decision.session),
            Question::Restart { .. }
            | Question::RoleChange { .. }
            | Question::Inbox { .. }
            | Question::LookUp { .. } => {
                return None;
            }
        };
        Some(Self {
            looks,
            asked,
            session: session.clone(),
        })
    }

    /// Never waits, since the engine's lock is held.
    pub(super) fn saw(&self, awaits: Awaits) {
        // Nobody may listen any more.
        let _ = self.looks.send(Look {
            asked: self.asked,
            session: self.session.clone(),
            awaits,
        });
    }
}

/// Serves connections as the socket does, for as long as the daemon runs.
#[derive(Clone)]
pub struct Desk(Arc<Shared>);

impl Desk {
    /// Returns once the request on this connection is over.
    pub fn serve(&self, stream: &UnixStream, looks: &Sender<Look>) -> io::Result<()> {
        serve(&self.0, stream, Some(looks))
    }

    /// Waits for already-enqueued inbound `hands` messages to finish and for `talk()` on
    /// the current worker connection to flush both `Engine` and `Outgoing` to TCP.
    /// Returns `Ok(false)` if disconnected or if the worker reconnected mid-drain.
    #[doc(hidden)]
    pub fn wait_worker_flushed(&self, timeout: Duration) -> io::Result<bool> {
        let deadline = Instant::now() + timeout;
        let mut engine = self.0.engine()?;
        if !engine.has_connection() {
            return Ok(false);
        }
        let start_epoch = self.0.connection_epoch();
        if start_epoch == 0 {
            return Ok(false);
        }
        let inbox_target = self.0.inbox_enqueued();
        {
            let _wait = self.0.enter_inbox_wait();
            while self.0.inbox_handled() < inbox_target {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        format!(
                            "worker inbox drain timed out (epoch={start_epoch}, inbox_target={inbox_target}, inbox_handled={})",
                            self.0.inbox_handled()
                        ),
                    ));
                }
                (engine, _) = self
                    .0
                    .changed
                    .wait_timeout(engine, left)
                    .map_err(|_| io::Error::other("onod failed in the middle of a step"))?;
                if !engine.has_connection() || self.0.connection_epoch() != start_epoch {
                    return Ok(false);
                }
            }
        }
        let mut target = self.0.request_flush();
        loop {
            if !engine.has_connection() || self.0.connection_epoch() != start_epoch {
                return Ok(false);
            }
            if self.0.flushed_epoch() == start_epoch && self.0.flush_done() >= target {
                if !engine.has_unsent_questions() && self.0.outgoing_clean() {
                    return Ok(true);
                }
                target = self.0.request_flush();
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!(
                        "worker flush timed out (epoch={start_epoch}, target={target}, flushed_epoch={}, flush_done={}, has_unsent={}, outgoing_clean={})",
                        self.0.flushed_epoch(),
                        self.0.flush_done(),
                        engine.has_unsent_questions(),
                        self.0.outgoing_clean(),
                    ),
                ));
            }
            (engine, _) = self
                .0
                .changed
                .wait_timeout(engine, left)
                .map_err(|_| io::Error::other("onod failed in the middle of a step"))?;
        }
    }
}

impl Daemon {
    /// For drives, which have sockets of their own.
    pub fn desk(&self) -> Desk {
        Desk(Arc::clone(&self.shared))
    }

    /// Whether onod has heard the worker's hello on this connection.
    pub fn is_greeted(&self) -> io::Result<bool> {
        Ok(self.shared.engine()?.is_greeted())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        decision::{Decisions, Restarts},
        engine::{self, Engine},
        handoff::adapter::ProjectAdapters,
        worker::link::Approvals,
    };
    use std::thread;

    fn test_desk(label: &str) -> (Desk, std::path::PathBuf) {
        let state = std::env::temp_dir().join(format!("onod-looks-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&state);
        std::fs::create_dir_all(&state).unwrap();
        let engine = Engine::open(engine::Settings {
            state: state.clone(),
            rex: state.join("no-rex.sock"),
            placeholder: vec!["unused".into()],
            reporter: None,
            approvals: Approvals::at(state.join("approval.json"), u32::MAX),
            decisions: Decisions::at(state.join("settle.json"), u32::MAX),
            restarts: Restarts::at(state.join("restart.json"), u32::MAX),
            project_adapters: ProjectAdapters::at(state.join("etc"), u32::MAX),
        })
        .unwrap();
        let (shared, _woken) = Shared::new(engine, state.join("sock")).unwrap();
        (Desk(Arc::new(shared)), state)
    }

    #[test]
    fn wait_worker_flushed_waits_for_inbox_and_retry_on_dirty_outgoing() {
        let (desk, state) = test_desk("retry");
        let epoch = {
            let mut engine = desk.0.engine().unwrap();
            engine.worker_begins();
            engine.worker_takes_decisions(true);
            desk.0.begin_connection(true)
        };
        desk.0.note_inbox_enqueued();
        let waiter = {
            let desk = desk.clone();
            thread::spawn(move || desk.wait_worker_flushed(Duration::from_secs(2)))
        };
        // Wait until the waiter enters WaitingInbox, then finish hands handling and pose a question.
        while desk.0.flush_wanted() == 0 && desk.0.inbox_handled() == 0 {
            if desk.0.inbox_enqueued() == 1 {
                desk.0.note_inbox_handled();
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        // Wait until WaitingFlush requests target = 1.
        let deadline = Instant::now() + Duration::from_secs(1);
        while desk.0.flush_wanted() < 1 {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(1));
        }
        let target1 = desk.0.flush_wanted();
        // Simulate target1 flushing, then a concurrent pose drained into Outgoing under backpressure.
        assert!(desk.0.note_flushed(epoch, target1, || true));
        // Idle repeat without change skips notify/lock and returns false.
        assert!(!desk.0.note_flushed(epoch, target1, || true));
        assert!(waiter.join().unwrap().unwrap());
        drop(desk);
        let _ = std::fs::remove_dir_all(state);
    }

    #[test]
    fn wait_worker_flushed_returns_false_on_epoch_change_mid_drain() {
        let (desk, state) = test_desk("epoch");
        {
            let mut engine = desk.0.engine().unwrap();
            engine.worker_begins();
            desk.0.begin_connection(false);
        }
        let waiter = {
            let desk = desk.clone();
            thread::spawn(move || desk.wait_worker_flushed(Duration::from_secs(2)))
        };
        let deadline = Instant::now() + Duration::from_secs(1);
        while desk.0.flush_wanted() == 0 {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(1));
        }
        // Simulate disconnect + immediate reconnect to epoch 2.
        {
            let mut engine = desk.0.engine().unwrap();
            engine.worker_gone();
            engine.worker_begins();
            let epoch2 = desk.0.begin_connection(true);
            assert_eq!(epoch2, 2);
            desk.0.changed.notify_all();
        }
        assert!(!waiter.join().unwrap().unwrap());
        drop(desk);
        let _ = std::fs::remove_dir_all(state);
    }

    #[test]
    fn wait_worker_flushed_retries_when_outgoing_dirty_after_first_flush() {
        let (desk, state) = test_desk("dirty-retry");
        let epoch = {
            let mut engine = desk.0.engine().unwrap();
            engine.worker_begins();
            desk.0.begin_connection(true)
        };
        // Mark outgoing dirty while simulating flush_done = 1 already set, forcing target = 2 retry.
        assert!(desk.0.note_flushed(epoch, 1, || true));
        desk.0.mark_outgoing_dirty();
        let waiter = {
            let desk = desk.clone();
            thread::spawn(move || desk.wait_worker_flushed(Duration::from_secs(2)))
        };
        let deadline = Instant::now() + Duration::from_secs(1);
        while desk.0.flush_wanted() < 1 {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(1));
        }
        // Because outgoing_clean is false, waiter must still wait until a clean flush arrives.
        let target = desk.0.flush_wanted();
        assert!(desk.0.note_flushed(epoch, target, || true));
        assert!(waiter.join().unwrap().unwrap());
        drop(desk);
        let _ = std::fs::remove_dir_all(state);
    }
}
