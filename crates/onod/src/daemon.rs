//! Runs the engine: one thread for Rex and the deadlines, one per connection to
//! the socket. The engine's lock puts everything in one order.
use crate::{
    caller::{self, Caller},
    engine::{Action, Engine, HookAnswer, HostCommand, Next, Question, Settings, Told, new_id},
    handoff::{self, adapter::Turns},
    ipc::{self, Patience, Receiver, Request, Response},
    report::{BadSummary, Mark, Refused, Summary},
    worker::{self, WorkerStatus},
};
use ono_harnesses::event::{Event, Harness, HostReport, ReportState};
use ono_rex::MuxDriver;
use std::{
    collections::BTreeMap,
    fmt,
    fs::{self, Permissions},
    io::{self, Write},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::Sender,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

mod inbox;
pub mod looks;
mod park;
mod reading;
mod restart;

use looks::{Awaits, Look, Watcher};

/// How long a hook waits for its tab to become known. It still has to be
/// answered within a second.
const UNKNOWN_TAB: Duration = Duration::from_millis(300);
/// How long the worker may take to answer `ono settle`. Less than `ono` waits.
const WORKER_ANSWERS: Duration = Duration::from_secs(10);

/// The two clocks used for the worker's greeting and answers. Drives can advance
/// these independently of process scheduling, without changing Rex or socket I/O.
#[derive(Clone, Default)]
pub struct WorkerClock(Option<(Instant, Arc<std::sync::atomic::AtomicU64>)>);

impl WorkerClock {
    pub fn paused() -> Self {
        Self(Some((Instant::now(), Arc::default())))
    }

    pub fn advance_ms(&self, ms: u64) {
        if let Some((_, elapsed)) = &self.0 {
            elapsed.fetch_add(ms, std::sync::atomic::Ordering::SeqCst);
        }
    }

    pub(crate) fn awake_ms(&self) -> u64 {
        use crate::delivery::Clock;
        match &self.0 {
            Some((_, ms)) => ms.load(std::sync::atomic::Ordering::SeqCst),
            None => crate::clock::SystemClock.awake_ms(),
        }
    }

    fn now(&self) -> Instant {
        match &self.0 {
            Some((start, _)) => *start + Duration::from_millis(self.awake_ms()),
            None => Instant::now(),
        }
    }
}

pub(crate) struct Shared {
    worker_clock: WorkerClock,
    engine: Mutex<Engine>,
    /// Told after every step, for those who watch the log.
    changed: Condvar,
    /// The same for the connection to the worker, which waits on its socket too.
    waker: UnixStream,
    /// Why the daemon stops, once it does.
    stopped: Mutex<Option<io::Result<()>>>,
    stopping: Condvar,
    socket: PathBuf,
    /// Which call may run the adapter of a project.
    turns: Turns,
    /// Per-daemon monotonic worker connection generation (drive flush barrier).
    connection_epoch: AtomicU64,
    /// Inbound worker messages pushed into `hands` on the current connection.
    inbox_enqueued: AtomicU64,
    /// Inbound worker messages finished by `hands` on the current connection.
    inbox_handled: AtomicU64,
    /// Active `Desk::wait_worker_flushed` callers awaiting `hands` inbox quiescence.
    inbox_waiters: AtomicU64,
    /// Flush sequence requested by `Desk::wait_worker_flushed`; stays 0 in production.
    flush_wanted: AtomicU64,
    /// Connection epoch of the last completed `talk()` flush.
    flushed_epoch: AtomicU64,
    /// Highest `flush_wanted` sequence flushed on `flushed_epoch`.
    flush_done: AtomicU64,
    /// True only when `Connection::outgoing` is empty and the last `say()` did not block.
    outgoing_clean: AtomicBool,
}

pub(crate) struct InboxWaitGuard<'a>(&'a Shared);
impl Drop for InboxWaitGuard<'_> {
    fn drop(&mut self) {
        self.0.inbox_waiters.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Shared {
    /// And the other end of the waker.
    pub(crate) fn new(engine: Engine, socket: PathBuf) -> io::Result<(Self, UnixStream)> {
        let (waker, woken) = UnixStream::pair()?;
        waker.set_nonblocking(true)?;
        woken.set_nonblocking(true)?;
        let shared = Self {
            worker_clock: engine.worker_clock.clone(),
            engine: Mutex::new(engine),
            changed: Condvar::new(),
            waker,
            stopped: Mutex::new(None),
            stopping: Condvar::new(),
            socket,
            turns: Turns::default(),
            connection_epoch: AtomicU64::new(0),
            inbox_enqueued: AtomicU64::new(0),
            inbox_handled: AtomicU64::new(0),
            inbox_waiters: AtomicU64::new(0),
            flush_wanted: AtomicU64::new(0),
            flushed_epoch: AtomicU64::new(0),
            flush_done: AtomicU64::new(0),
            outgoing_clean: AtomicBool::new(true),
        };
        Ok((shared, woken))
    }

    /// Starts a new worker connection generation under the `engine` lock, strictly after
    /// any previous connection's `hands` thread has joined.
    pub(crate) fn begin_connection(&self, outgoing_empty: bool) -> u64 {
        self.inbox_enqueued.store(0, Ordering::SeqCst);
        self.inbox_handled.store(0, Ordering::SeqCst);
        self.outgoing_clean.store(outgoing_empty, Ordering::SeqCst);
        self.connection_epoch.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub(crate) fn connection_epoch(&self) -> u64 {
        self.connection_epoch.load(Ordering::SeqCst)
    }

    pub(crate) fn mark_outgoing_dirty(&self) {
        self.outgoing_clean.store(false, Ordering::SeqCst);
    }

    pub(crate) fn outgoing_clean(&self) -> bool {
        self.outgoing_clean.load(Ordering::SeqCst)
    }

    pub(crate) fn note_inbox_enqueued(&self) {
        self.inbox_enqueued.fetch_add(1, Ordering::SeqCst);
    }

    pub(crate) fn inbox_enqueued(&self) -> u64 {
        self.inbox_enqueued.load(Ordering::SeqCst)
    }

    pub(crate) fn inbox_handled(&self) -> u64 {
        self.inbox_handled.load(Ordering::SeqCst)
    }

    pub(crate) fn enter_inbox_wait(&self) -> InboxWaitGuard<'_> {
        self.inbox_waiters.fetch_add(1, Ordering::SeqCst);
        InboxWaitGuard(self)
    }

    pub(crate) fn note_inbox_handled(&self) {
        self.inbox_handled.fetch_add(1, Ordering::SeqCst);
        if self.inbox_waiters.load(Ordering::SeqCst) != 0
            && let Ok(_engine) = self.engine()
        {
            self.changed.notify_all();
        }
    }

    pub(crate) fn request_flush(&self) -> u64 {
        let target = self.flush_wanted.fetch_add(1, Ordering::SeqCst) + 1;
        self.announce();
        target
    }

    pub(crate) fn flush_wanted(&self) -> u64 {
        self.flush_wanted.load(Ordering::SeqCst)
    }

    pub(crate) fn flushed_epoch(&self) -> u64 {
        self.flushed_epoch.load(Ordering::SeqCst)
    }

    pub(crate) fn flush_done(&self) -> u64 {
        self.flush_done.load(Ordering::SeqCst)
    }

    /// Records a completed non-blocked `talk()` flush on `epoch`, preserving the global
    /// `engine -> outgoing` lock order and avoiding idle lock/notify churn when unchanged.
    pub(crate) fn note_flushed(
        &self,
        epoch: u64,
        seq: u64,
        is_outgoing_empty: impl FnOnce() -> bool,
    ) -> bool {
        if self.flushed_epoch.load(Ordering::SeqCst) == epoch
            && self.flush_done.load(Ordering::SeqCst) >= seq
            && self.outgoing_clean.load(Ordering::SeqCst)
        {
            return false;
        }
        let Ok(_engine) = self.engine() else {
            return false;
        };
        if self.connection_epoch.load(Ordering::SeqCst) != epoch || !is_outgoing_empty() {
            return false;
        }
        let prev_epoch = self.flushed_epoch.load(Ordering::SeqCst);
        let prev_done = self.flush_done.load(Ordering::SeqCst);
        let was_clean = self.outgoing_clean.load(Ordering::SeqCst);
        let next_done = if prev_epoch != epoch {
            self.flushed_epoch.store(epoch, Ordering::SeqCst);
            self.flush_done.store(seq, Ordering::SeqCst);
            seq
        } else {
            let max = prev_done.max(seq);
            self.flush_done.store(max, Ordering::SeqCst);
            max
        };
        self.outgoing_clean.store(true, Ordering::SeqCst);
        let changed = prev_epoch != epoch || next_done != prev_done || !was_clean;
        if changed {
            self.changed.notify_all();
        }
        changed
    }

    /// A step that panicked may have left half a decision in memory, never on
    /// disk. Whoever comes next stops the daemon instead of building on it.
    pub(crate) fn engine(&self) -> io::Result<MutexGuard<'_, Engine>> {
        let engine = self
            .engine
            .lock()
            .map_err(|_| io::Error::other("onod failed in the middle of a step"))?;
        // Another onod may have the state directory already.
        if self.is_stopping() {
            return Err(io::Error::other("onod stops"));
        }
        Ok(engine)
    }
    /// Lets others at the engine until something has changed, or for `limit`.
    fn wait_for_change(&self, limit: Duration) -> io::Result<()> {
        let engine = self.engine()?;
        let _ = self
            .changed
            .wait_timeout(engine, limit)
            .map_err(|_| io::Error::other("onod failed in the middle of a step"))?;
        Ok(())
    }
    fn announce(&self) {
        self.changed.notify_all();
        // If it is full, there is enough to wake up for already.
        let _ = (&self.waker).write(&[0]);
    }
    pub(crate) fn set_worker(&self, status: WorkerStatus) -> io::Result<()> {
        self.engine()?.set_worker(status);
        Ok(())
    }
    fn stop(&self, why: io::Result<()>) {
        let mut stopped = self.stopped.lock().unwrap_or_else(PoisonError::into_inner);
        stopped.get_or_insert(why);
        self.stopping.notify_all();
        self.announce();
    }
    pub(crate) fn is_stopping(&self) -> bool {
        self.stopped
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }
}

pub struct Daemon {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

impl Daemon {
    pub fn start(settings: Settings) -> io::Result<Self> {
        Self::start_with_clock(settings, WorkerClock::default())
    }

    pub fn start_with_clock(settings: Settings, clock: WorkerClock) -> io::Result<Self> {
        let state = &settings.state;
        fs::create_dir_all(state)?;
        fs::set_permissions(state, Permissions::from_mode(0o700))?;
        let socket = ipc::socket(state);
        let mut engine = Engine::open(settings.clone())?;
        engine.worker_clock = clock;
        // The log's lock says that no other daemon uses this directory.
        match fs::remove_file(&socket) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let listener = UnixListener::bind(&socket)?;
        fs::set_permissions(&socket, Permissions::from_mode(0o600))?;
        let (shared, woken) = Shared::new(engine, socket)?;
        let shared = Arc::new(shared);
        let run = |f: fn(&Arc<Shared>)| {
            let shared = Arc::clone(&shared);
            thread::spawn(move || f(&shared))
        };
        let threads = vec![run(follow), {
            let shared = Arc::clone(&shared);
            thread::spawn(move || accept(&shared, &listener))
        }];
        // Nobody waits for these two. They can be in the middle of a handshake, and once
        // onod stops they can change nothing.
        {
            let (shared, settings) = (Arc::clone(&shared), settings.clone());
            thread::spawn(move || {
                worker::history::run(&shared, &settings.state, &settings.approvals);
            });
        }
        {
            let shared = Arc::clone(&shared);
            thread::spawn(move || {
                worker::run(&shared, &settings.state, &settings.approvals, &woken);
            });
        }
        Ok(Self { shared, threads })
    }

    /// What the worker's messages do. Nothing on the local socket gets here.
    pub fn with<T>(&self, f: impl FnOnce(&mut Engine) -> io::Result<T>) -> io::Result<T> {
        change(&self.shared, f)
    }

    /// None if it is not known yet whether a tab opened, or has closed and not only
    /// moved. Repeat the command until there is an answer. It opens nothing twice.
    pub fn command(&self, command: &HostCommand) -> io::Result<Option<HostReport>> {
        carry_out(&self.shared, command, || true)
    }

    /// Returns when the disk fails or a step panics. launchd then starts onod again.
    pub fn wait(&self) -> io::Result<()> {
        let mut stopped = self
            .shared
            .stopped
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(why) = stopped.take() {
                *stopped = Some(Ok(()));
                return why;
            }
            stopped = self
                .shared
                .stopping
                .wait(stopped)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.shared.stop(Ok(()));
        // Wakes the thread that waits for connections.
        let _ = UnixStream::connect(&self.shared.socket);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
        // Whoever is still being served can change nothing from here on.
        let engine = self.shared.engine.lock();
        let _ = engine.unwrap_or_else(PoisonError::into_inner).close();
    }
}

fn follow(shared: &Arc<Shared>) {
    while !shared.is_stopping() {
        let step = shared.engine().and_then(|mut engine| engine.step());
        shared.announce();
        match step {
            Ok((Some(queue), wait)) => queue.wait(wait),
            Ok((None, wait)) => thread::sleep(wait),
            Err(error) => shared.stop(Err(error)),
        }
    }
}

fn accept(shared: &Arc<Shared>, listener: &UnixListener) {
    for stream in listener.incoming() {
        if shared.is_stopping() {
            return;
        }
        // Out of files, perhaps. Connections that end make room.
        let Ok(stream) = stream else {
            thread::sleep(Duration::from_millis(100));
            continue;
        };
        let shared = Arc::clone(shared);
        thread::spawn(move || {
            if let Err(error) = serve(&shared, &stream, None)
                && let Ok(mut engine) = shared.engine()
            {
                engine.note(&format!("a connection failed: {error}"));
            }
        });
    }
}

/// What onod does with a hook once it gets to it, with the engine's lock held. `ono hook`
/// can have waited for that longer than it does (specs/late-hook.spock), so this asks first,
/// and once. One that still waits is heard in time, also if it gives up from here on: the
/// agent goes on either way, and only the answer is lost. Returns the answer, if any.
pub fn hear(
    engine: &mut Engine,
    said: &mut Receiver<&UnixStream>,
    caller: &Caller,
    harness: Harness,
    event: &str,
    payload: &[u8],
) -> io::Result<Option<HookAnswer>> {
    match said.patience() {
        Patience::Waits => engine.hook(caller, harness, event, payload).map(Some),
        Patience::GaveUp => {
            if !engine.late_hook(caller, harness, event, payload)? {
                engine.refuse(harness, event, "it had given up on onod");
            }
            Ok(None)
        }
        Patience::Gone => {
            engine.refuse(harness, event, "it was gone before onod got to it");
            Ok(None)
        }
    }
}

fn serve(
    shared: &Arc<Shared>,
    stream: &UnixStream,
    looks: Option<&Sender<Look>>,
) -> io::Result<()> {
    let caller = caller::connected(stream)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut said = Receiver::new(stream);
    let Some(request) = said.receive()? else {
        return Ok(());
    };
    match request {
        Request::Hook {
            harness,
            event,
            payload,
        } => {
            wait_for_tab(shared, &caller)?;
            let payload = payload.as_bytes();
            let answer = change(shared, |engine| {
                hear(engine, &mut said, &caller, harness, &event, payload)
            })?;
            let Some(answer) = answer else {
                return Ok(());
            };
            let response = if answer.is_early {
                // Pi takes an empty answer for a sign that onod has heard of a compaction.
                Response::Error {
                    message: "onod does not know this tab yet".into(),
                }
            } else {
                Response::Hook {
                    output: answer.output.clone(),
                }
            };
            ipc::send(stream, &response)?;
            change(shared, |engine| engine.answered(&answer))
        }
        Request::Open { request, open } => {
            let session = new_id()?;
            let command = HostCommand {
                request,
                session,
                action: Action::OpenByHand(open),
            };
            let report = carry_out(shared, &command, || true)?;
            let response = match report {
                Some(HostReport::HostResult {
                    session, result, ..
                }) => Response::Opened { session, result },
                Some(_) => Response::Error {
                    message: "unexpected answer".into(),
                },
                None => Response::Error {
                    message: format!(
                        "Rex did not say whether the tab opened. onod is finding out: see {} in `ono ls`",
                        command.session
                    ),
                },
            };
            ipc::send(stream, &response)
        }
        Request::ReportStatus {
            state,
            summary,
            marks,
        } => {
            let taken = take_report(shared, &mut said, &caller, state, &summary, &marks)?;
            let response = match taken {
                Ok(()) => Response::Done,
                Err(Untaken::Report(Refused::HungUp)) => return Ok(()),
                Err(why) => Response::Error {
                    message: why.to_string(),
                },
            };
            ipc::send(stream, &response)
        }
        Request::ChangeRole { change } => change_role(shared, stream, &caller, change),
        Request::Inbox { read } => inbox::read(shared, stream, &caller, read),
        Request::InboxWrite { sign, entry } => inbox::write(shared, stream, &caller, sign, *entry),
        Request::Record { sign, proposal } => {
            inbox::record(shared, stream, &caller, sign, *proposal)
        }
        Request::HandoffStatus { task, wakes } => {
            let found = reading::read(shared, stream, &caller, |store, project, ono, adapter| {
                if ono.verifies {
                    handoff::records::status(store, project, &task, wakes, ono, adapter)
                } else {
                    handoff::status(store, project, &task, wakes, ono, adapter)
                }
            })?;
            let response = match found {
                Ok(status) => Response::HandoffStatus {
                    status: Box::new(status),
                },
                Err(why) => Response::Error {
                    message: why.to_string(),
                },
            };
            ipc::send(stream, &response)
        }
        Request::HandoffPending { wakes } => {
            let found = reading::read(shared, stream, &caller, |store, project, ono, adapter| {
                if ono.verifies {
                    handoff::records::pending(store, project, wakes, ono, adapter)
                } else {
                    handoff::pending(store, project, wakes, ono, adapter)
                }
            })?;
            let response = match found {
                Ok(pending) => Response::HandoffPending { pending },
                Err(why) => Response::Error {
                    message: why.to_string(),
                },
            };
            ipc::send(stream, &response)
        }
        Request::RestartPlan { targets } => {
            let sessions = restart::plan(shared, &targets, &caller)?;
            ipc::send(stream, &Response::RestartPlan { sessions })
        }
        Request::Restart { approval } => restart::run(shared, stream, &caller, &approval),
        Request::Focus { session } => {
            let found = shared.engine()?.focusing(&session);
            let focused =
                found.and_then(|(driver, tab)| driver.focus(&tab).map_err(|e| e.to_string()));
            let response = match focused {
                Ok(()) => Response::Done,
                Err(message) => Response::Error { message },
            };
            ipc::send(stream, &response)
        }
        Request::Strays { session } => {
            let strays = shared.engine()?.strays(&session);
            let tabs = strays.and_then(|s| s.list().map_err(|e| e.to_string()));
            let response = match tabs {
                Ok(tabs) => Response::Strays { tabs },
                Err(message) => Response::Error { message },
            };
            ipc::send(stream, &response)
        }
        Request::NoTab { session, shown } => {
            let strays = shared.engine()?.strays(&session);
            let tabs = strays.and_then(|s| s.list().map_err(|e| e.to_string()));
            let known = |tab: &str| shown.iter().any(|s| s.tab == tab);
            let settled = match tabs {
                Ok(tabs) if tabs.iter().any(|t| !known(&t.tab)) => {
                    Err("another tab has appeared, so look again".into())
                }
                Ok(_) => change(shared, |engine| engine.settle_without_tab(&session))?,
                Err(message) => Err(message),
            };
            let response = match settled {
                Ok(()) => Response::Done,
                Err(message) => Response::Error { message },
            };
            ipc::send(stream, &response)
        }
        Request::Undecided { session } => {
            let told = ask_worker(shared, stream, Question::Prompts { session }, None, looks)?;
            let response = match told {
                Ok(Told::Prompts(prompts)) => Response::Undecided { prompts },
                Ok(
                    Told::Settled
                    | Told::RoleChanged
                    | Told::Restart(_)
                    | Told::Found(_)
                    | Told::Inbox(_),
                ) => Response::Done,
                Err(message) => Response::Error { message },
            };
            ipc::send(stream, &response)
        }
        Request::Settle { settle } => {
            let approved = shared.engine()?.approved(&settle);
            let response = match approved {
                None => Response::NotApproved,
                Some(decide) => match ask_worker(shared, stream, decide, None, looks)? {
                    Ok(_) => Response::Done,
                    Err(message) => Response::Error { message },
                },
            };
            ipc::send(stream, &response)
        }
        Request::Adopt {
            session,
            name,
            emoji,
        } => {
            let session = match session {
                Some(session) => Ok(session),
                None => shared.engine()?.agent_of(&caller),
            };
            let adopted = match session {
                Ok(session) => adopt(shared, stream, &session, name, emoji)?.map(|()| session),
                Err(message) => Err(message),
            };
            let response = match adopted {
                Ok(session) => Response::Adopted { session },
                Err(message) => Response::Error { message },
            };
            ipc::send(stream, &response)
        }
        Request::List => {
            let sessions = shared.engine()?.sessions();
            ipc::send(stream, &Response::Sessions { sessions })
        }
        Request::Status => {
            let status = shared.engine()?.status();
            ipc::send(stream, &Response::Status { status })
        }
        Request::Watch { session, all } => watch(shared, stream, session.as_deref(), all),
    }
}

/// The tab can be so new that onod does not know yet who runs in it.
fn wait_for_tab(shared: &Shared, caller: &Caller) -> io::Result<()> {
    wait_until_known(
        || Ok(shared.engine()?.may_know_soon(caller)),
        |left| shared.wait_for_change(left),
    )
}

/// The wait of a hook for its tab, whoever goes on with the engine meanwhile.
/// `wait_for_change` returns once something may have changed, and at the latest after the
/// time that it is given.
pub fn wait_until_known(
    may_know_soon: impl Fn() -> io::Result<bool>,
    wait_for_change: impl Fn(Duration) -> io::Result<()>,
) -> io::Result<()> {
    let deadline = Instant::now() + UNKNOWN_TAB;
    while may_know_soon()? {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        wait_for_change(left)?;
    }
    Ok(())
}

enum Untaken {
    Summary(BadSummary),
    Report(Refused),
}
impl fmt::Display for Untaken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Summary(why) => why.fmt(f),
            Self::Report(why) => why.fmt(f),
        }
    }
}

fn take_report(
    shared: &Shared,
    said: &mut Receiver<&UnixStream>,
    caller: &Caller,
    state: ReportState,
    summary: &str,
    marks: &[Mark],
) -> io::Result<Result<(), Untaken>> {
    let summary = match Summary::new(summary) {
        Ok(summary) => summary,
        Err(why) => return Ok(Err(Untaken::Summary(why))),
    };
    wait_for_tab(shared, caller)?;
    wait_for_hello(shared, || true)?;
    let taken = change(shared, |engine| {
        let waits = || said.patience() == Patience::Waits;
        engine.report_status(caller, marks, state, &summary, waits)
    })?;
    Ok(taken.map_err(Untaken::Report))
}

/// Until the worker has registered the agent and onod has drawn the line, or one of the
/// two is not going to happen.
fn adopt(
    shared: &Shared,
    stream: &UnixStream,
    session: &str,
    name: Option<String>,
    emoji: Option<String>,
) -> io::Result<Result<(), String>> {
    wait_for_hello(shared, || true)?;
    let asked = change(shared, |engine| engine.ask_to_adopt(session, name, emoji))?;
    let request = match asked {
        Ok(request) => request,
        Err(message) => return Ok(Err(message)),
    };
    if let Some(result) = wait_for(shared, stream, None, |engine| engine.asked(&request))? {
        return Ok(result);
    }
    shared.engine()?.forget_ask(&request);
    Ok(Err("nobody waits for it".into()))
}

/// The same direct process check as a handoff read. There is no store, signing hook
/// or claim of main-agent identity here. The trust boundary is the tab (RFD 0018).
/// Tab wait, hello wait, and worker reply share one 10 s budget (`WORKER_ANSWERS`,
/// strictly below the worker's 30 s `HOST_WAIT_MS` delete timeout).
fn change_role(
    shared: &Shared,
    stream: &UnixStream,
    caller: &Caller,
    change: ipc::RoleChange,
) -> io::Result<()> {
    let until = shared.worker_clock.now() + WORKER_ANSWERS;
    wait_for_tab(shared, caller)?;
    let waiting = || shared.worker_clock.now() < until && !gone(stream);
    if !wait_for_hello(shared, waiting)? || shared.worker_clock.now() >= until {
        if gone(stream) {
            return Ok(());
        }
        return ipc::send(
            stream,
            &Response::Error {
                message: "the time for this call was over".into(),
            },
        );
    }
    let reader = shared.engine()?.reader(caller);
    let response = match reader {
        Err(why) => Response::Error {
            message: why.to_string(),
        },
        Ok(reader) => {
            let question = Question::RoleChange {
                session: reader.session,
                project: reader.project,
                change,
            };
            match ask_worker(shared, stream, question, Some(until), None)? {
                Ok(Told::RoleChanged) => Response::Done,
                Ok(_) => Response::Error {
                    message: ipc::ROLE_UNCERTAIN.into(),
                },
                Err(message) => Response::Error { message },
            }
        }
    };
    if gone(stream) {
        return Ok(());
    }
    ipc::send(stream, &response)
}

/// For `ono settle`, and for what an agent reads of a task. `until` is when the whole call has to be over, if it has an end.
fn ask_worker(
    shared: &Shared,
    stream: &UnixStream,
    question: Question,
    until: Option<Instant>,
    looks: Option<&Sender<Look>>,
) -> io::Result<Result<Told, String>> {
    let watcher = looks.and_then(|looks| Watcher::of(&question, looks));
    let watcher = watcher.as_ref();
    let has_time = || until.is_none_or(|until| shared.worker_clock.now() < until);
    let is_worth_it = || has_time() && (until.is_none() || !gone(stream));
    if !watch_for_hello(shared, watcher, is_worth_it)? || !has_time() {
        return Ok(Err("the time for this call was over".into()));
    }
    let late = match question {
        Question::RoleChange { .. } => ipc::ROLE_UNCERTAIN,
        Question::Inbox { .. } | Question::LookUp { .. } => "the worker did not answer in time",
        Question::Prompts { .. } | Question::Restart { .. } => {
            "the worker did not answer in time: run this again"
        }
        Question::Decide(_) => {
            "the worker did not answer in time, so it is not known whether the prompt was settled: run this again"
        }
    };
    let request = match change(shared, |engine| {
        if gone(stream) {
            return Ok(Err("nobody waits for the answer".into()));
        }
        if !has_time() {
            return Ok(Err("the time for this call was over".into()));
        }
        engine.pose(question)
    })? {
        Ok(request) => request,
        Err(message) => return Ok(Err(message)),
    };
    let deadline = shared.worker_clock.now() + WORKER_ANSWERS;
    let limit = Some(until.map_or(deadline, |until| until.min(deadline)));
    let answer = |engine: &mut Engine| {
        let told = engine.told(&request);
        if let (None, Some(watcher)) = (&told, watcher) {
            watcher.saw(Awaits::Answer {
                request: request.clone(),
                is_connected: engine.has_connection(),
            });
        }
        told
    };
    if let Some(told) = wait_for(shared, stream, limit, answer)? {
        return Ok(told);
    }
    shared.engine()?.forget_question(&request);
    Ok(Err(late.into()))
}

/// A worker may still say what it knows. False if it has not, and there is no more reason to wait for it.
fn wait_for_hello(shared: &Shared, is_worth_it: impl Fn() -> bool) -> io::Result<bool> {
    watch_for_hello(shared, None, is_worth_it)
}

fn watch_for_hello(
    shared: &Shared,
    watcher: Option<&Watcher<'_>>,
    is_worth_it: impl Fn() -> bool,
) -> io::Result<bool> {
    let awaits_hello = || -> io::Result<bool> {
        let engine = shared.engine()?;
        let silent_ms = engine.silence_before_hello();
        if let (Some(silent_ms), Some(watcher)) = (silent_ms, watcher) {
            watcher.saw(Awaits::Hello { silent_ms });
        }
        Ok(silent_ms.is_some())
    };
    while awaits_hello()? {
        if !is_worth_it() {
            return Ok(false);
        }
        shared.wait_for_change(Duration::from_millis(100))?;
    }
    Ok(true)
}

/// None once the caller has gone, or after `limit`.
fn wait_for<T>(
    shared: &Shared,
    stream: &UnixStream,
    limit: Option<Instant>,
    mut answer: impl FnMut(&mut Engine) -> Option<T>,
) -> io::Result<Option<T>> {
    stream.set_nonblocking(true)?;
    let answer = loop {
        if let Some(answer) = answer(&mut *shared.engine()?) {
            break Some(answer);
        }
        if gone(stream) || limit.is_some_and(|limit| shared.worker_clock.now() >= limit) {
            break None;
        }
        shared.wait_for_change(Duration::from_millis(200))?;
    };
    stream.set_nonblocking(false)?;
    Ok(answer)
}

/// Rex may take seconds to answer, so the engine's lock is not held meanwhile.
///
/// None if the outcome is not known yet, see `Daemon::command`, or if the command is no
/// longer `wanted` before it has begun.
pub(crate) fn carry_out(
    shared: &Shared,
    command: &HostCommand,
    wanted: impl Fn() -> bool,
) -> io::Result<Option<HostReport>> {
    if let Action::Park { after } = command.action {
        return park::carry_out(shared, command, after, wanted);
    }
    loop {
        let next = change(shared, |engine| {
            if wanted() {
                engine.begin(command)
            } else {
                Ok(Next::Unknown)
            }
        })?;
        match next {
            Next::Done(report) => return Ok(Some(report)),
            Next::Unknown => return Ok(None),
            Next::Wait => shared.wait_for_change(Duration::from_millis(100))?,
            Next::Rex(work) => {
                let finished = work.run();
                return change(shared, |engine| engine.complete(finished));
            }
        }
    }
}

/// Between the two looks before a tab is closed.
const SECOND_LOOK: Duration = Duration::from_secs(1);

/// Takes a look at a tab. If that is the first of two, and it has `found_nothing`, the time for
/// the second one has come when this returns.
fn first_look<T>(
    shared: &Shared,
    look: impl FnOnce(&mut Engine) -> io::Result<T>,
    found_nothing: impl FnOnce(&T) -> bool,
) -> io::Result<T> {
    let found = change(shared, look)?;
    if found_nothing(&found) {
        thread::sleep(SECOND_LOOK);
    }
    Ok(found)
}

/// An error here is about the disk, so the daemon cannot go on with it.
pub(crate) fn change<T>(
    shared: &Shared,
    f: impl FnOnce(&mut Engine) -> io::Result<T>,
) -> io::Result<T> {
    let result = f(&mut *shared.engine()?);
    shared.announce();
    if let Err(error) = &result {
        shared.stop(Err(io::Error::new(error.kind(), error.to_string())));
    }
    result
}

fn watch(shared: &Shared, stream: &UnixStream, only: Option<&str>, all: bool) -> io::Result<()> {
    // By session, where its log began and the last event of it.
    type Seen = BTreeMap<String, (u64, u32)>;
    let mut seen = Seen::new();
    let fresh = |engine: &Engine, seen: &mut Seen| -> Vec<Event> {
        let mut events = Vec::new();
        for session in engine.log().sessions() {
            if only.is_some_and(|id| id != session.id()) {
                continue;
            }
            let (line, last) = seen.entry(session.id().to_owned()).or_default();
            if *line != session.line() {
                (*line, *last) = (session.line(), 0);
            }
            for event in session.events().iter().filter(|e| e.sequence > *last) {
                events.push(event.clone());
            }
            *last = session.events().back().map_or(*last, |e| e.sequence);
        }
        events
    };
    let mut engine = shared.engine()?;
    if only.is_some_and(|id| engine.log().session(id).is_err()) {
        drop(engine);
        let message = "there is no such session".into();
        return ipc::send(stream, &Response::Error { message });
    }
    if !all {
        fresh(&engine, &mut seen);
    }
    stream.set_nonblocking(true)?;
    while !shared.is_stopping() {
        let mut events = fresh(&engine, &mut seen);
        if events.is_empty() {
            (engine, _) = shared
                .changed
                .wait_timeout(engine, Duration::from_secs(1))
                .map_err(|_| io::Error::other("onod failed in the middle of a step"))?;
            events = fresh(&engine, &mut seen);
        }
        drop(engine);
        // Nothing more is said on this connection, so anything to read is its end.
        if gone(stream) {
            return Ok(());
        }
        stream.set_nonblocking(false)?;
        for event in events {
            ipc::send(stream, &Response::Event { event })?;
        }
        stream.set_nonblocking(true)?;
        engine = shared.engine()?;
    }
    Ok(())
}

/// Nothing more is said on these connections, so anything to read is the end. It never waits, also if the stream would.
pub(crate) fn gone(stream: &UnixStream) -> bool {
    !ipc::is_silent(stream)
}

fn default_rex_dir(home: &Path) -> PathBuf {
    if cfg!(target_vendor = "apple") {
        home.join("Library/Application Support/rex")
    } else {
        home.join(".local/state/rex")
    }
}

/// The default Rex server socket for `home`.
pub fn default_rex(home: &Path) -> PathBuf {
    default_rex_dir(home).join("server.sock")
}

/// Refuses the server that people and Axo use. Until cutover onod may only work
/// on one of its own (RFD 0001's checklist, "Rules while both exist").
pub fn allowed_rex(socket: &Path, home: &Path) -> Result<(), String> {
    let default = default_rex_dir(home);
    if !socket.is_absolute() {
        return Err(format!("{} is not an absolute path", socket.display()));
    }
    let resolve = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let parent = resolve(socket.parent().unwrap_or(socket));
    if parent.starts_with(resolve(&default)) || resolve(socket).starts_with(resolve(&default)) {
        return Err(format!(
            "{} is the default Rex server, which Axo still watches",
            socket.display()
        ));
    }
    Ok(())
}

/// How `onod` and `ono daemon run` start. Returns only when something failed.
pub fn run(settings: Settings, home: &Path) -> io::Result<()> {
    run_with_default_rex(settings, home, false)
}

/// Starts `onod`, optionally allowing the default Rex server after cutover.
pub fn run_with_default_rex(
    settings: Settings,
    home: &Path,
    allow_default: bool,
) -> io::Result<()> {
    if !allow_default {
        allowed_rex(&settings.rex, home).map_err(io::Error::other)?;
    } else if !settings.rex.is_absolute() {
        return Err(io::Error::other(format!(
            "{} is not an absolute path",
            settings.rex.display()
        )));
    }
    Daemon::start(settings)?.wait()
}
