//! How git is started. Nothing of the caller's environment or of anybody's configuration reaches it.

use std::env;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};

const NAME: &str = "ono-handoff";
const DATE: &str = "@0 +0000";

/// These win over the configuration of the repository. The first two make Git sync all that it writes, on macOS as well. The last
/// one is about a file that is ignored here anyway, and whatever Git complains of counts as trouble.
const SETTINGS: [&str; 8] = [
    "-c",
    "core.fsync=all",
    "-c",
    "core.fsyncMethod=fsync",
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "advice.graftFileDeprecated=false",
];

/// Only what this crate needs. A name and a date are here since Git may note who moved a ref, and would ask the system for them.
const ENVIRONMENT: [(&str, &str); 13] = [
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_CONFIG_GLOBAL", "/dev/null"),
    ("GIT_NO_REPLACE_OBJECTS", "1"),
    ("GIT_NO_LAZY_FETCH", "1"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_AUTHOR_NAME", NAME),
    ("GIT_AUTHOR_EMAIL", ""),
    ("GIT_AUTHOR_DATE", DATE),
    ("GIT_COMMITTER_NAME", NAME),
    ("GIT_COMMITTER_EMAIL", ""),
    ("GIT_COMMITTER_DATE", DATE),
    // Its messages are read.
    ("LC_ALL", "C"),
    ("LANGUAGE", ""),
];

/// One repository.
#[derive(Clone, Debug)]
pub(super) struct Git {
    dir: PathBuf,
}

/// How a git ended, if it did so by itself.
pub(super) struct Ended {
    pub code: i32,
    pub stdout: Vec<u8>,
    /// Trimmed. Git says there what it leaves out, also if the code is 0.
    pub stderr: String,
}

impl Ended {
    /// The whole answer, if nothing went wrong.
    pub fn text(self) -> Result<String, String> {
        if self.code != 0 || !self.stderr.is_empty() {
            return Err(self.reason());
        }
        String::from_utf8(self.stdout).map_err(|error| error.to_string())
    }

    pub fn reason(&self) -> String {
        if self.stderr.is_empty() {
            format!("git ended with {}", self.code)
        } else {
            self.stderr.clone()
        }
    }
}

impl Git {
    /// `dir` is absolute, so that it does not matter where the caller is.
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new("git");
        for (name, _) in env::vars_os() {
            if name.as_encoded_bytes().starts_with(b"GIT_") {
                command.env_remove(name);
            }
        }
        command
            .envs(ENVIRONMENT)
            .current_dir(&self.dir)
            .arg("--git-dir")
            .arg(&self.dir)
            .args(SETTINGS)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    pub fn start(&self, args: &[&str]) -> Result<Child, String> {
        self.command(args)
            .spawn()
            .map_err(|error| format!("git cannot be started: {error}"))
    }

    /// Waits for this git, and for no other one. An error if it did not start, or if it was killed: then nobody knows how far it
    /// came.
    pub fn run(&self, args: &[&str], stdin: &[u8]) -> Result<Ended, String> {
        let mut child = self.start(args)?;
        let written = match child.stdin.take() {
            Some(mut pipe) => pipe.write_all(stdin),
            None => Ok(()),
        };
        let output = child
            .wait_with_output()
            .map_err(|error| format!("git cannot be waited for: {error}"))?;
        // It can end before it has read all, and then it says why.
        if let Err(error) = written
            && error.kind() != ErrorKind::BrokenPipe
        {
            return Err(format!("git cannot be written to: {error}"));
        }
        Ok(Ended {
            code: code(output.status)?,
            stdout: output.stdout,
            stderr: message(&output.stderr),
        })
    }
}

pub(super) fn code(status: ExitStatus) -> Result<i32, String> {
    status
        .code()
        .ok_or_else(|| format!("git was killed ({status})"))
}

pub(super) fn message(stderr: &[u8]) -> String {
    String::from_utf8_lossy(stderr).trim().to_owned()
}
