//! One run of an adapter: a process group of its own, with nothing of onod's but three pipes.
use crate::handoff::adapter::{Failure, GLANCE, PATH};
use std::{
    env,
    io::{self, ErrorKind, Read, Write},
    os::{
        fd::{AsRawFd, RawFd},
        unix::process::CommandExt,
    },
    path::Path,
    process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio},
    time::Instant,
};

/// Of an answer, with its newline. A list of evidence needs a small part of that.
const LONGEST: usize = 64 * 1024;
/// How much of the error output is kept.
const KEPT: usize = 4 * 1024;
/// What is still read of the error output once the program is gone. Somebody else can have it open, and write without end.
const REST: usize = 16 * KEPT;

pub(super) struct Program {
    child: Child,
    /// Until the program is ended.
    pipes: Option<Pipes>,
    /// What it wrote, and nobody has looked at yet.
    said: Vec<u8>,
    aside: Aside,
}

struct Pipes {
    questions: ChildStdin,
    answers: ChildStdout,
    /// None once it is closed.
    errors: Option<ChildStderr>,
}

/// The end of the error output.
#[derive(Default)]
struct Aside(Vec<u8>);
impl Aside {
    fn add(&mut self, more: &[u8]) {
        self.0.extend_from_slice(more);
        let old = self.0.len().saturating_sub(KEPT);
        self.0.drain(..old);
    }
}

impl Program {
    pub fn start(copy: &Path) -> io::Result<Self> {
        let folder = copy.parent().ok_or(ErrorKind::NotFound)?;
        let home = env::home_dir().ok_or_else(|| io::Error::other("there is no home directory"))?;
        let mut command = Command::new(copy);
        command
            .current_dir(folder)
            .env_clear()
            .env("HOME", home)
            .env("LANG", "C.UTF-8")
            .env("PATH", PATH)
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let count = most_files();
        // SAFETY: between fork and exec it only makes system calls.
        unsafe {
            command.pre_exec(move || {
                keep_no_files(count);
                Ok(())
            });
        }
        let mut child = command.spawn()?;
        let pipes = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let (Some(questions), Some(answers), Some(errors)) = pipes else {
            return Err(io::Error::other("it has no pipes"));
        };
        let files = [
            questions.as_raw_fd(),
            answers.as_raw_fd(),
            errors.as_raw_fd(),
        ];
        let program = Self {
            child,
            pipes: Some(Pipes {
                questions,
                answers,
                errors: Some(errors),
            }),
            said: vec![],
            aside: Aside::default(),
        };
        // If this fails, the program is ended as it is dropped.
        files.into_iter().try_for_each(never_wait)?;
        Ok(program)
    }

    /// Writes the question, and gives the line that comes next. That can be one from before the question.
    pub fn exchange(
        &mut self,
        question: &[u8],
        until: Instant,
        is_waited_for: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>, Failure> {
        let Self {
            pipes, said, aside, ..
        } = self;
        let Some(pipes) = pipes else {
            return Err(Failure::Ended);
        };
        let mut left = question;
        let mut has_ended = false;
        loop {
            if left.is_empty()
                && let Some(end) = said.iter().position(|byte| *byte == b'\n')
            {
                if end >= LONGEST {
                    return Err(Failure::TooLong);
                }
                return Ok(said.drain(..=end).collect());
            }
            if has_ended {
                return Err(Failure::Ended);
            }
            // Nobody reads on before the question is written, so there is no line in so much.
            let is_full = said.len() >= LONGEST;
            if is_full && left.is_empty() {
                return Err(Failure::TooLong);
            }
            if !is_waited_for() {
                return Err(Failure::NobodyWaits);
            }
            let ready = pipes.wait(!left.is_empty(), !is_full, until)?;
            if ready.errors {
                pipes.read_errors(aside);
            }
            if ready.questions {
                match pipes.questions.write(left) {
                    Ok(count) => left = &left[count..],
                    Err(error) if is_for_later(&error) => {}
                    Err(_) => return Err(Failure::Ended),
                }
            }
            if ready.answers {
                let mut part = [0; 8 * 1024];
                match pipes.answers.read(&mut part) {
                    Ok(0) => has_ended = true,
                    Ok(count) => said.extend_from_slice(&part[..count]),
                    Err(error) if is_for_later(&error) => {}
                    Err(_) => has_ended = true,
                }
            }
        }
    }

    /// Ends the whole group, and returns the end of what it wrote to its error output. A child with a session of its own is in another
    /// group and can keep both outputs open, so nobody waits for these to close.
    pub fn end(&mut self) -> Vec<u8> {
        let Some(mut pipes) = self.pipes.take() else {
            return vec![];
        };
        // Before the program is waited for: after that its number can belong to others. That it is gone already is no matter.
        if let Ok(group) = libc::pid_t::try_from(self.child.id()) {
            // SAFETY: kill has no preconditions, and the group is that of a child that nobody has waited for.
            unsafe { libc::kill(-group, libc::SIGKILL) };
        }
        // It can have gone to another group.
        let _ = self.child.kill();
        let _ = self.child.wait();
        let mut most = REST;
        while most > 0 {
            match pipes.read_errors(&mut self.aside) {
                0 => break,
                count => most = most.saturating_sub(count),
            }
        }
        std::mem::take(&mut self.aside.0)
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        self.end();
    }
}

#[derive(Default)]
struct Ready {
    questions: bool,
    answers: bool,
    errors: bool,
}

impl Pipes {
    /// Until one of them is ready, and not for long at once. The error output is always read, so that it cannot block the program.
    fn wait(&self, writes: bool, reads: bool, until: Instant) -> Result<Ready, Failure> {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Failure::TooSlow);
        }
        // A file below zero is left out.
        let wanted = |file: Option<RawFd>, events| libc::pollfd {
            fd: file.unwrap_or(-1),
            events,
            revents: 0,
        };
        let errors = self.errors.as_ref().map(AsRawFd::as_raw_fd);
        let mut files = [
            wanted(writes.then(|| self.questions.as_raw_fd()), libc::POLLOUT),
            wanted(reads.then(|| self.answers.as_raw_fd()), libc::POLLIN),
            wanted(errors, libc::POLLIN),
        ];
        let left = left.min(GLANCE);
        // Not less than what is left, or it would turn in circles at the end.
        let left = libc::c_int::try_from(left.as_millis() + 1).unwrap_or(libc::c_int::MAX);
        // SAFETY: `files` is writable for its length.
        let count = unsafe { libc::poll(files.as_mut_ptr(), files.len() as libc::nfds_t, left) };
        if count < 0 {
            let error = io::Error::last_os_error();
            return match error.kind() {
                ErrorKind::Interrupted => Ok(Ready::default()),
                _ => Err(Failure::NotRun(error.to_string())),
            };
        }
        // An end or an error counts too: the next call says which it is.
        let [questions, answers, errors] = files.map(|file| file.revents != 0);
        Ok(Ready {
            questions,
            answers,
            errors,
        })
    }

    /// How much there was at once.
    fn read_errors(&mut self, aside: &mut Aside) -> usize {
        let Some(errors) = &mut self.errors else {
            return 0;
        };
        let mut part = [0; KEPT];
        match errors.read(&mut part) {
            Ok(count) if count > 0 => {
                aside.add(&part[..count]);
                count
            }
            Err(error) if is_for_later(&error) => 0,
            Ok(_) | Err(_) => {
                self.errors = None;
                0
            }
        }
    }
}

fn is_for_later(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted)
}

fn never_wait(file: RawFd) -> io::Result<()> {
    // SAFETY: the callers own the file.
    let is_set = unsafe {
        let flags = libc::fcntl(file, libc::F_GETFL);
        flags >= 0 && libc::fcntl(file, libc::F_SETFL, flags | libc::O_NONBLOCK) >= 0
    };
    if is_set {
        return Ok(());
    }
    Err(io::Error::last_os_error())
}

/// Every open file has a lower number than this.
fn most_files() -> RawFd {
    // SAFETY: it has no preconditions.
    unsafe { libc::getdtablesize() }
}

/// Every file but the first three closes as the program starts. The files of onod are made so, but another thread may be about to say
/// that of one, and libraries can forget it. It must not allocate or take a lock, since it runs between fork and exec.
fn keep_no_files(count: RawFd) {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: it only marks files of this process.
        let done = unsafe {
            libc::syscall(
                libc::SYS_close_range,
                3 as libc::c_uint,
                libc::c_uint::MAX,
                libc::CLOSE_RANGE_CLOEXEC,
            )
        };
        if done == 0 {
            return;
        }
    }
    for file in 3..count {
        // SAFETY: the same. A number without a file is an error, which does no harm.
        unsafe { libc::fcntl(file, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
}
