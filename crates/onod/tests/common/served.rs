//! A daemon with one live tab and the test as the other end of the worker socket.
#![allow(dead_code)]
use crate::{
    assigned, id,
    machine::*,
    parent,
    records::{PROJECT, Repository, offer, text},
    rex_server::{self, RexServer},
};
use ono_harnesses::event::Harness;
use onod::{
    config::Config,
    daemon::WorkerClock,
    handoff::adapter::Limits,
    ipc::{self, Receiver, Request, Response},
    log::Log,
    names::Names,
    worker::WorkerStatus,
};
use serde_json::json;
use std::{
    net::TcpStream,
    os::unix::net::UnixStream,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket};

/// Its worker, and a tab whose agent is whoever has started this test.
pub struct Served {
    pub socket: WebSocket<TcpStream>,
    pub machine: Machine,
    _rex: RexServer,
    pub _repository: Repository,
}
impl Served {
    pub fn new(features: &[&str]) -> Self {
        Self::with(features, Limits::USUAL)
    }
    pub fn with(features: &[&str], limits: Limits) -> Self {
        Self::connect(Some(features), limits)
    }
    pub fn connect(features: Option<&[&str]>, limits: Limits) -> Self {
        Self::clocked(features, limits, WorkerClock::default())
    }
    pub fn timed(features: &[&str], limits: Limits, clock: WorkerClock) -> Self {
        Self::clocked(Some(features), limits, clock)
    }
    fn clocked(features: Option<&[&str]>, limits: Limits, clock: WorkerClock) -> Self {
        let mut machine = Machine::new(None);
        machine.worker_clock = clock;
        machine.limits = limits;
        let mut log = Log::open(machine.state().join("sessions")).unwrap();
        let place = rex_server::place(&machine.dir.0);
        log.place("s", Harness::Claude, "boot", place, Names::default(), None)
            .unwrap();
        log.assign("s", assigned(Some(PROJECT))).unwrap();
        drop(log);
        let repository = Repository::new(&machine.dir.0.join("records.git"));
        let named = text(&format!("ono-offer:{}", offer(1)), offer(1));
        repository
            .publish(&id(PROJECT), 1, vec![named], Some("mac:s"))
            .unwrap();
        let rex = RexServer::start(short(), parent().pid);
        machine.rex = rex.socket.clone();
        let link = machine.link(TOKEN);
        machine.approve(&link);
        link.save(&machine.state()).unwrap();
        machine.start_with_reporter(Some(machine.dir.0.join("ono")));
        let mut socket = tungstenite::accept(machine.knock()).unwrap();
        // Only now: with a config onod also connects for transcripts, and could do so first.
        let (mut config, revision) = Config::edit(&machine.state()).unwrap();
        config
            .handoffs
            .insert(id(PROJECT), repository.path().to_owned());
        revision.save(&config).unwrap();
        if let Some(features) = features {
            let hello = json!({"type": "hello", "features": features, "adopted": []});
            socket.send(Message::text(hello.to_string())).unwrap();
        }
        let deadline = Instant::now() + LIMIT;
        let is_there = |machine: &Machine| {
            let daemon = machine.daemon.as_ref().unwrap();
            daemon
                .with(|e| Ok(!e.log().session("s")?.closing()))
                .unwrap()
        };
        while !is_there(&machine) {
            assert!(Instant::now() < deadline, "{}", machine.journal());
            thread::sleep(Duration::from_millis(5));
        }
        // Before that it says that there is no connection.
        machine.until("connection", |s| {
            matches!(s, WorkerStatus::Connected { .. })
        });
        Self {
            socket,
            machine,
            _rex: rex,
            _repository: repository,
        }
    }

    pub fn ask(&self, request: Request) -> JoinHandle<Response> {
        let onod = UnixStream::connect(ipc::socket(&self.machine.state())).unwrap();
        thread::spawn(move || {
            ipc::send(&onod, &request).unwrap();
            Receiver::new(&onod).receive().unwrap().unwrap()
        })
    }
}
