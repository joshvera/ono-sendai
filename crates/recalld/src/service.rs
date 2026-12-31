//! One writer. The listener queues complete requests. Only read-only requests
//! may run while the writer holds a staged batch of harness input.
use crate::{Error, Record, Result, Status, db, directory, maintenance::Family};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, Permissions},
    io::{self, BufRead, BufReader, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            fs::{FileTypeExt, PermissionsExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::Path,
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

const PERIOD: Duration = Duration::from_secs(300);
const SOCKET: &str = "recalld.sock";

#[derive(Serialize, Deserialize)]
pub enum Request {
    Status,
    Preview(String),
    Forget(String),
    Redact,
}

#[derive(Serialize, Deserialize)]
pub enum Reply {
    Status(Status),
    Preview(Family),
    Waiting,
    Forgotten,
    Redacted(usize),
    Failed(String),
}

fn send(socket: &mut UnixStream, reply: &Reply) -> Result<()> {
    let mut data = serde_json::to_vec(reply)?;
    data.push(b'\n');
    socket.write_all(&data)?;
    Ok(())
}

fn same_user(socket: &UnixStream) -> Result<()> {
    #[cfg(target_os = "macos")]
    let user = {
        let (mut uid, mut gid) = (0, 0);
        // SAFETY: both outputs are live and the descriptor belongs to socket.
        if unsafe { libc::getpeereid(socket.as_raw_fd(), &mut uid, &mut gid) } != 0 {
            return Err(io::Error::last_os_error().into());
        }
        uid
    };
    #[cfg(target_os = "linux")]
    let user = {
        let mut peer = libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let mut size = size_of::<libc::ucred>() as libc::socklen_t;
        // SAFETY: the supplied buffer is a ucred of the stated size.
        if unsafe {
            libc::getsockopt(
                socket.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&raw mut peer).cast(),
                &mut size,
            )
        } != 0
        {
            return Err(io::Error::last_os_error().into());
        }
        peer.uid
    };
    // SAFETY: geteuid takes no arguments and cannot fail.
    if user != unsafe { libc::geteuid() } {
        return Err("wrong socket owner".into());
    }
    Ok(())
}

struct Job {
    socket: UnixStream,
    request: Request,
}

impl Job {
    fn read(socket: UnixStream) -> Result<Self> {
        same_user(&socket)?;
        let timeout = Some(Duration::from_secs(5));
        socket.set_read_timeout(timeout)?;
        socket.set_write_timeout(timeout)?;
        let mut data = Vec::new();
        BufReader::new((&socket).take(4096)).read_until(b'\n', &mut data)?;
        if !data.ends_with(b"\n") {
            return Err("expected a short command".into());
        }
        Ok(Self {
            request: serde_json::from_slice(&data)?,
            socket,
        })
    }

    fn answer(mut self, reply: Result<Reply>) {
        let _ = send(
            &mut self.socket,
            &reply.unwrap_or_else(|e| Reply::Failed(e.to_string())),
        );
    }

    fn answer_read(self, record: &Record) -> Option<Self> {
        let response = match &self.request {
            Request::Status => record.status().map(Reply::Status),
            Request::Preview(name) => record.family(name).map(Reply::Preview),
            _ => return Some(self),
        };
        self.answer(response);
        None
    }

    fn run(mut self, record: &mut Record) {
        let mut told = false;
        let mut progress = |state: &Record| {
            if state.progress.waiting_for_readers && !told {
                let _ = send(&mut self.socket, &Reply::Waiting);
                told = true;
            }
            Ok(())
        };
        let reply = match &self.request {
            Request::Forget(name) => record
                .forget_with(name, &mut progress)
                .map(|()| Reply::Forgotten),
            Request::Redact => record.redact(&mut progress).map(Reply::Redacted),
            _ => {
                self.answer_read(record);
                return;
            }
        };
        self.answer(reply)
    }
}

fn writer(mut record: Record, jobs: Receiver<Job>) -> Result<()> {
    let mut due = Instant::now();
    loop {
        if due <= Instant::now() {
            let mut next = None;
            let start = Instant::now();
            let _ = record.pass_with(&mut |record, _| {
                if let Ok(job) = jobs.try_recv() {
                    next = job.answer_read(record);
                    if next.is_some() {
                        return Err("pass interrupted by maintenance".into());
                    }
                }
                Ok(())
            });
            if let Some(job) = next {
                // pass_with has returned and dropped its entire in-flight batch.
                record.progress.last_error = None;
                job.run(&mut record);
                continue;
            }
            due = start + PERIOD;
        }
        match jobs.recv_timeout(due.saturating_duration_since(Instant::now())) {
            Ok(job) => job.run(&mut record),
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return Err("listener stopped".into()),
        }
    }
}

pub fn run(home: &Path) -> Result<()> {
    let record = Record::open(home)?;
    let path = directory(home).join(SOCKET);
    match path.symlink_metadata() {
        Ok(m) if m.file_type().is_socket() => fs::remove_file(&path)?,
        Ok(_) => return Err("unexpected file at the socket path".into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let listener = UnixListener::bind(&path)?;
    fs::set_permissions(&path, Permissions::from_mode(0o600))?;
    let (sender, jobs) = mpsc::sync_channel(32);
    thread::Builder::new()
        .name("recalld commands".into())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { break };
                if let Ok(job) = Job::read(stream)
                    && sender.send(job).is_err()
                {
                    break;
                }
            }
        })?;
    writer(record, jobs)
}

/// Whether there is only nobody at the socket. A start does not help against
/// anything else, and to say that nobody answered would hide it.
fn is_down(error: &Error) -> bool {
    error.downcast_ref::<io::Error>().is_some_and(|e| {
        matches!(
            e.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
        )
    })
}

/// A command never opens the databases. The caller can ask launchd for a
/// start, but cannot take the lock or become a second writer.
pub fn ask(home: &Path, command: Request, start: impl FnOnce() -> Result<()>) -> Result<Reply> {
    let dir = directory(home);
    let connect = || -> Result<UnixStream> {
        db::private_directory(&dir)?;
        let socket = UnixStream::connect(dir.join(SOCKET))?;
        same_user(&socket)?;
        Ok(socket)
    };
    let mut socket = match connect() {
        Ok(s) => s,
        Err(e) if !is_down(&e) => return Err(e),
        Err(_) => {
            let deadline = Instant::now() + Duration::from_secs(5);
            let started = start();
            loop {
                match connect() {
                    Ok(s) => break s,
                    Err(e) if !is_down(&e) => return Err(e),
                    Err(_) => {}
                }
                if Instant::now() >= deadline {
                    let reason = started.err().map(|e| format!(" ({e})")).unwrap_or_default();
                    return Err(format!("recalld did not answer within 5 seconds{reason}").into());
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
    };
    serde_json::to_writer(&socket, &command)?;
    socket.write_all(b"\n")?;
    for line in BufReader::new(socket).lines() {
        match serde_json::from_str(&line?)? {
            Reply::Waiting => eprintln!("Waiting for active readers to release the record log."),
            Reply::Failed(reason) => return Err(reason.into()),
            reply => return Ok(reply),
        }
    }
    Err("recalld disconnected before completing the command".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(record: &mut Record, command: Request) -> Reply {
        // No listener or service. Exercise a single real request on a pair
        // of connected local descriptors owned by this test.
        let (mut client, server) = UnixStream::pair().unwrap();
        serde_json::to_writer(&client, &command).unwrap();
        client.write_all(b"\n").unwrap();
        Job::read(server).unwrap().run(record);
        serde_json::from_reader(client).unwrap()
    }

    #[test]
    fn commands_reply_with_the_committed_record_state() {
        use crate::support::{Home, old};
        let home = Home::new();
        let path = home.claude("pair", "first\n");
        let mut record = home.record();
        record.pass().unwrap();
        old(&home);
        assert!(matches!(request(&mut record, Request::Status),
            Reply::Status(s) if s.sessions == 1 && s.older_rules == 1));
        assert!(matches!(
            request(&mut record, Request::Redact),
            Reply::Redacted(0)
        ));
        assert_eq!(home.scalar("SELECT count(*) FROM part WHERE rules=0"), 0);
        assert!(matches!(
            request(&mut record, Request::Forget("invalid".into())),
            Reply::Failed(_)
        ));
        let session = "claude-pair".to_owned();
        let Reply::Preview(family) = request(&mut record, Request::Preview(session.clone())) else {
            panic!("expected a family preview");
        };
        assert!(family.recorded);
        assert_eq!(family.names, std::slice::from_ref(&session));
        assert_eq!(family.paths, [path.display().to_string()]);
        assert_eq!(record.status().unwrap().sessions, 1);
        assert!(matches!(
            request(&mut record, Request::Forget(session)),
            Reply::Forgotten
        ));
        assert_eq!(record.status().unwrap().sessions, 0);
        home.absent("claude-pair");
    }

    #[test]
    fn a_command_says_at_once_that_the_directory_is_not_safe() {
        use crate::support::Home;
        use std::os::unix::fs::symlink;
        let home = Home::new();
        let dir = home.dir();
        fs::create_dir_all(&dir).unwrap();
        fs::set_permissions(&dir, Permissions::from_mode(0o750)).unwrap();
        let ask = || {
            let begun = Instant::now();
            let error = super::ask(&home.0, Request::Status, || {
                panic!("a start cannot help");
            });
            assert!(begun.elapsed() < Duration::from_secs(4));
            error.err().unwrap().to_string()
        };
        assert!(ask().contains("0700"));
        let real = dir.with_file_name("real");
        fs::rename(&dir, &real).unwrap();
        fs::set_permissions(&real, Permissions::from_mode(0o700)).unwrap();
        symlink(&real, &dir).unwrap();
        assert!(ask().contains("not a link"));
    }

    #[test]
    fn a_command_starts_a_daemon_that_is_not_there() {
        use crate::support::Home;
        for case in ["no directory", "no socket", "nobody listens"] {
            let home = Home::short();
            let dir = home.dir();
            let bind = || {
                let _ = fs::remove_file(dir.join(SOCKET));
                UnixListener::bind(dir.join(SOCKET))
            };
            if case != "no directory" {
                drop(home.record());
            }
            if case == "nobody listens" {
                drop(bind().unwrap());
            }
            let mut answering = None;
            let reply = ask(&home.0, Request::Redact, || {
                let record = home.record();
                let listener = bind()?;
                answering = Some(thread::spawn(move || {
                    let mut record = record;
                    let (socket, _) = listener.accept().unwrap();
                    Job::read(socket).unwrap().run(&mut record);
                }));
                Ok(())
            });
            assert!(matches!(reply.unwrap(), Reply::Redacted(0)), "{case}");
            answering.unwrap().join().unwrap();
        }
    }

    #[test]
    fn truncated_and_oversized_commands_never_become_jobs() {
        for data in [b"\"Redact\"".to_vec(), vec![b'a'; 4096]] {
            let (mut client, server) = UnixStream::pair().unwrap();
            client.write_all(&data).unwrap();
            client.shutdown(std::net::Shutdown::Write).unwrap();
            assert!(Job::read(server).is_err());
        }
    }
}
