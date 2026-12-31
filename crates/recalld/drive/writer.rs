//! The real writer in a process of its own. It stops where a pass or a command
//! can be interrupted, and says what it has in memory if it is asked. So it can
//! be killed like the daemon, and nobody has to take the driver's word for it.
use crate::support::Home;
use recalld::{Point, Record, Result};
use serde::{Deserialize, Serialize};
use std::{
    env,
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

#[derive(Serialize, Deserialize)]
pub enum Ask {
    /// It stops once more, when it has the list of files and has opened none.
    Pass {
        stops_with_the_list: bool,
    },
    Redact,
    Forget(String),
    Go,
    Fail,
    /// No file can grow, for this process alone.
    DiskIsFull(bool),
    Knows {
        session: String,
        text: String,
    },
    Follows(PathBuf),
    PassesOver(PathBuf),
    HasSaidAnError,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone, Copy)]
pub enum At {
    Listed,
    Gathered,
    Rewritten,
    Cleaned,
    Stored,
    Forgotten,
    /// In a command: between two of its transactions, or since somebody reads.
    Between,
    Ended,
}

#[derive(Serialize, Deserialize)]
enum Tell {
    Is(bool),
    At(At),
}

fn tell(what: &Tell) -> Result<()> {
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, what)?;
    out.write_all(b"\n")?;
    Ok(out.flush()?)
}

fn hear() -> Result<Ask> {
    let mut line = String::new();
    if io::stdin().lock().read_line(&mut line)? == 0 {
        return Err("the driver has gone".into());
    }
    Ok(serde_json::from_str(&line)?)
}

fn disk_is_full(is_full: bool) -> Result<()> {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: both calls get a valid limit, and the signal is only ignored, so
    // a write that is too long fails like any other.
    let is_set = unsafe {
        libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
        libc::getrlimit(libc::RLIMIT_FSIZE, &raw mut limit) == 0 && {
            limit.rlim_cur = if is_full { 0 } else { limit.rlim_max };
            libc::setrlimit(libc::RLIMIT_FSIZE, &raw const limit) == 0
        }
    };
    if is_set {
        Ok(())
    } else {
        Err(io::Error::last_os_error().into())
    }
}

fn answer(record: &Record, ask: Ask) -> Result<()> {
    tell(&Tell::Is(match ask {
        Ask::Knows { session, text } => record.knows(&session, &text),
        Ask::Follows(path) => record.follows(&path),
        Ask::PassesOver(path) => record.passes_over(&path),
        Ask::HasSaidAnError => record.status()?.progress.last_error.is_some(),
        Ask::DiskIsFull(is_full) => {
            disk_is_full(is_full)?;
            true
        }
        _ => return Err("not a question".into()),
    }))
}

fn stop(record: &Record, at: At) -> Result<()> {
    tell(&Tell::At(at))?;
    loop {
        match hear()? {
            Ask::Go => return Ok(()),
            Ask::Fail => return Err("it was asked to end".into()),
            ask => answer(record, ask)?,
        }
    }
}

/// What the process does that `Writer::start` begins.
pub fn run(home: &Path) -> Result<()> {
    let mut record = Record::open(home)?;
    tell(&Tell::At(At::Ended))?;
    loop {
        // How it ended can be seen in the files, in memory and in the status.
        let _ = match hear()? {
            Ask::Pass {
                mut stops_with_the_list,
            } => record.pass_with(&mut |record, at| {
                let at = match at {
                    Point::Reading if std::mem::take(&mut stops_with_the_list) => At::Listed,
                    Point::Reading => return Ok(()),
                    Point::Gathered => At::Gathered,
                    Point::Rewritten => At::Rewritten,
                    Point::Cleaned => At::Cleaned,
                    Point::Stored => At::Stored,
                    Point::Forgotten => At::Forgotten,
                };
                stop(record, at)
            }),
            Ask::Redact => record
                .redact(&mut |record| stop(record, At::Between))
                .map(|_| ()),
            Ask::Forget(name) => record.forget_with(&name, &mut |record| stop(record, At::Between)),
            ask => {
                answer(&record, ask)?;
                continue;
            }
        };
        tell(&Tell::At(At::Ended))?;
    }
}

pub struct Writer {
    child: Child,
    asks: ChildStdin,
    tells: BufReader<ChildStdout>,
    pub at: At,
}

impl Writer {
    pub fn start(home: &Home) -> Result<Self> {
        let mut child = Command::new(env::current_exe()?)
            .arg("writer")
            .arg(&home.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let asks = child.stdin.take().ok_or("no stdin")?;
        let tells = BufReader::new(child.stdout.take().ok_or("no stdout")?);
        let mut writer = Self {
            child,
            asks,
            tells,
            at: At::Ended,
        };
        writer.wait()?;
        Ok(writer)
    }

    fn say(&mut self, ask: &Ask) -> Result<Tell> {
        serde_json::to_writer(&mut self.asks, ask)?;
        self.asks.write_all(b"\n")?;
        self.hear()
    }

    fn hear(&mut self) -> Result<Tell> {
        let mut line = String::new();
        if self.tells.read_line(&mut line)? == 0 {
            return Err("the writer has gone".into());
        }
        Ok(serde_json::from_str(&line)?)
    }

    fn wait(&mut self) -> Result<At> {
        match self.hear()? {
            Tell::At(at) => self.at = at,
            Tell::Is(_) => return Err("an answer without a question".into()),
        }
        Ok(self.at)
    }

    pub fn is(&mut self, ask: &Ask) -> Result<bool> {
        match self.say(ask)? {
            Tell::Is(is) => Ok(is),
            Tell::At(at) => Err(format!("it went on to {at:?}").into()),
        }
    }

    /// Begins a job, or goes on with it, until one of these points or its end.
    pub fn until(&mut self, first: &Ask, points: &[At]) -> Result<At> {
        let mut ask = first;
        loop {
            match self.say(ask)? {
                Tell::At(at) => self.at = at,
                Tell::Is(_) => return Err("an answer, and no step".into()),
            }
            if self.at == At::Ended || points.contains(&self.at) {
                return Ok(self.at);
            }
            ask = &Ask::Go;
        }
    }

    pub fn pass(&mut self, points: &[At]) -> Result<At> {
        let stops_with_the_list = points.contains(&At::Listed);
        self.until(
            &Ask::Pass {
                stops_with_the_list,
            },
            points,
        )
    }

    /// If a job is on, it has to end now.
    pub fn give_way(&mut self) -> Result<()> {
        if self.at != At::Ended {
            self.until(&Ask::Fail, &[])?;
        }
        Ok(())
    }
}

/// Nothing is closed in order. It is a crash, like each end of the daemon.
impl Drop for Writer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
