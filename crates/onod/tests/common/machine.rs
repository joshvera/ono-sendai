//! onod itself, linked to a worker that a test plays.
#![allow(dead_code)]
use crate::common::*;
use onod::{
    daemon::{Daemon, WorkerClock},
    decision::{Decisions, Restarts},
    engine::Settings,
    handoff::adapter::{Limits, ProjectAdapters},
    worker::{
        WorkerStatus,
        link::{Approval, Approvals, HostName, Link, Token, WorkerUrl},
    },
};
use std::{
    fs::{self, Permissions},
    net::{TcpListener, TcpStream},
    os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt},
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};

pub const TOKEN: &str = "token-of-the-first-link-0123456789";
pub const OTHER: &str = "token-of-the-other-link-0123456789";
pub const LIMIT: Duration = Duration::from_secs(10);

/// A socket's path must be short, so not in the usual temporary directory.
pub fn short() -> Directory {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let id = std::process::id();
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = PathBuf::from(format!("/tmp/onod-worker-{id}-{next}"));
    fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
    Directory(path)
}

pub struct Machine {
    // First, so that the daemon ends before its files do.
    pub daemon: Option<Daemon>,
    pub worker: TcpListener,
    /// Where nobody answers, unless a test puts a server there.
    pub rex: PathBuf,
    pub dir: Directory,
    /// Of the calls that ask a project's adapter.
    pub limits: Limits,
    pub worker_clock: WorkerClock,
    /// The host's own directory, where its transcripts can be.
    host: Option<Directory>,
}

impl Machine {
    /// With the sessions that `host` has, and no Rex.
    pub fn new(host: Option<Host>) -> Self {
        let dir = short();
        let sessions = dir.0.join("state/sessions");
        fs::create_dir_all(&sessions).unwrap();
        let host = host.map(|host| {
            for entry in fs::read_dir(&host.dir.0).unwrap() {
                let entry = entry.unwrap();
                if entry.file_type().unwrap().is_file() {
                    fs::copy(entry.path(), sessions.join(entry.file_name())).unwrap();
                }
            }
            host.dir
        });
        Self {
            host,
            daemon: None,
            worker: TcpListener::bind("127.0.0.1:0").unwrap(),
            rex: dir.0.join("no-rex.sock"),
            limits: Limits::USUAL,
            worker_clock: WorkerClock::default(),
            dir,
        }
    }

    pub fn state(&self) -> PathBuf {
        self.dir.0.join("state")
    }
    pub fn link(&self, token: &str) -> Link {
        let port = self.worker.local_addr().unwrap().port();
        Link {
            worker: WorkerUrl::try_from(format!("http://127.0.0.1:{port}")).unwrap(),
            host: HostName::try_from("mac".to_owned()).unwrap(),
            token: Token::try_from(token.to_owned()).unwrap(),
        }
    }
    pub fn approve(&self, link: &Link) {
        let file = self.dir.0.join("approval.json");
        fs::write(&file, serde_json::to_vec(&Approval::from(link)).unwrap()).unwrap();
        fs::set_permissions(file, Permissions::from_mode(0o644)).unwrap();
    }
    pub fn start(&mut self) {
        self.start_with_reporter(None);
    }
    pub fn start_with_reporter(&mut self, reporter: Option<PathBuf>) {
        let settings = Settings {
            state: self.state(),
            rex: self.rex.clone(),
            placeholder: vec!["unused".into()],
            reporter,
            approvals: Approvals::at(
                self.dir.0.join("approval.json"),
                fs::metadata(&self.dir.0).unwrap().uid(),
            ),
            decisions: Decisions::at(
                self.dir.0.join("settle.json"),
                fs::metadata(&self.dir.0).unwrap().uid(),
            ),
            restarts: Restarts::at(
                self.dir.0.join("restart.json"),
                fs::metadata(&self.dir.0).unwrap().uid(),
            ),
            project_adapters: ProjectAdapters::at(
                self.dir.0.join("etc"),
                fs::metadata(&self.dir.0).unwrap().uid(),
            )
            .with_limits(self.limits),
        };
        self.daemon = Some(Daemon::start_with_clock(settings, self.worker_clock.clone()).unwrap());
    }
    pub fn linked(host: Option<Host>) -> Self {
        let mut machine = Self::new(host);
        let link = machine.link(TOKEN);
        machine.approve(&link);
        link.save(&machine.state()).unwrap();
        machine.start();
        machine
    }

    pub fn status(&self) -> WorkerStatus {
        let daemon = self.daemon.as_ref().unwrap();
        daemon.with(|e| Ok(e.status().worker)).unwrap()
    }
    pub fn until(&self, what: &str, f: impl Fn(&WorkerStatus) -> bool) {
        let deadline = Instant::now() + LIMIT;
        while !f(&self.status()) {
            assert!(Instant::now() < deadline, "no {what}: {:?}", self.status());
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    pub fn journal(&self) -> String {
        fs::read_to_string(self.state().join("onod.log")).unwrap()
    }

    pub fn knock(&self) -> TcpStream {
        self.worker.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + LIMIT;
        loop {
            match self.worker.accept() {
                Ok((stream, _)) => {
                    stream.set_nonblocking(false).unwrap();
                    stream.set_read_timeout(Some(LIMIT)).unwrap();
                    return stream;
                }
                Err(e) => assert!(Instant::now() < deadline, "{e}: {:?}", self.status()),
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
