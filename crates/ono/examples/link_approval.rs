//! Each step runs the link command in a child of the driver. Its stdin is the
//! token, stdout is the CLI output, and stderr records the two admin calls.
#[allow(dead_code)]
#[path = "../src/args.rs"]
mod args;
#[allow(dead_code)]
#[path = "../src/admin.rs"]
mod commands;
#[allow(dead_code)]
#[path = "../src/config.rs"]
mod config;
#[allow(dead_code)]
#[path = "../src/link.rs"]
mod link;

use onod::worker::link::{Approval, Approvals, HostName, Link, Token, WorkerUrl};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::{self, BufRead, Write},
    os::unix::fs::MetadataExt,
    path::Path,
    process::{Command, ExitCode, Stdio},
};

type Outcome = Result<ExitCode, String>;
type Failure = Box<dyn std::error::Error>;

// Even a regression in the approval check must not run sudo.
mod admin {
    pub(crate) use crate::commands::{quoted, write};

    pub fn sudo_asks() -> Result<bool, String> {
        eprintln!("PROBED");
        std::env::var("DRIVE_SUDO_ASKS")
            .map_err(|e| e.to_string())?
            .parse::<bool>()
            .map_err(|e| e.to_string())
    }

    pub fn sudo(command: &[String]) -> Result<(), String> {
        eprintln!("ASKED");
        let Some((program, args)) = command.split_first() else {
            return Err("missing approval command".into());
        };
        if program != "/bin/sh" {
            return Err("unexpected approval command".into());
        }
        crate::commands::run(std::process::Command::new(program).args(args), &[])
    }
}

#[cfg(test)]
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    TURN.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Request {
    Reset,
    Step { action: String },
    Quit,
}

#[derive(Default, Serialize)]
struct Observation {
    asks: bool,
    earlier: bool,
    no_sudo: bool,
    probed: bool,
    asked: bool,
    approved: bool,
    refused: bool,
    printed: bool,
    stored: bool,
    configured: bool,
}

fn approvals(root: &Path) -> io::Result<Approvals> {
    let owner = fs::metadata(root)?.uid();
    Ok(Approvals::at(root.join("approval.json"), owner))
}

fn attempt(action: &str, always_asks: bool) -> Result<Observation, Failure> {
    let (asks, earlier, no_sudo) = match action {
        "Link::ask" => (true, false, false),
        "Link::print" => (true, false, true),
        "Link::reuse" => (true, true, false),
        "Link::passwordless_ask" => (false, false, false),
        "Link::passwordless_print" => (false, false, true),
        "Link::passwordless_reuse" => (false, true, false),
        _ => return Err(format!("unknown action {action}").into()),
    };
    let root = env::temp_dir().join(format!("ono-link-drive-{}", std::process::id()));
    fs::create_dir(&root)?;
    let result = (|| -> Result<Observation, Failure> {
        let state = root.join("state");
        let approvals = approvals(&root)?;
        let link = Link {
            worker: WorkerUrl::try_from("https://worker.test".to_owned())?,
            host: HostName::try_from("desk".to_owned())?,
            token: Token::try_from("x".repeat(43))?,
        };
        if earlier {
            fs::write(
                approvals.file(),
                serde_json::to_vec(&Approval::from(&link))?,
            )?;
        }
        let mut command = Command::new(env::current_exe()?);
        command
            .current_dir(&root)
            .env("DRIVE_SUDO_ASKS", (asks || always_asks).to_string())
            .args(["link", "--state", "state", "--worker"])
            .arg(link.worker.to_string())
            .arg("--host")
            .arg(link.host.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if no_sudo {
            command.arg("--no-sudo");
        }
        let mut child = command.spawn()?;
        let token = String::from(link.token.clone());
        let sent = child
            .stdin
            .take()
            .ok_or("no token pipe")?
            .write_all(token.as_bytes());
        let output = child.wait_with_output()?;
        sent?;
        let stderr = String::from_utf8(output.stderr)?;
        let stdout = String::from_utf8(output.stdout)?;
        let refused = !output.status.success();
        if refused && !stderr.contains("asks for no password") {
            return Err(stderr.into());
        }
        Ok(Observation {
            asks,
            earlier,
            no_sudo,
            probed: stderr.lines().any(|line| line == "PROBED"),
            asked: stderr.lines().any(|line| line == "ASKED"),
            approved: approvals.allow(&link),
            refused,
            printed: stdout.lines().any(|line| line.starts_with("sudo -k ")),
            stored: Link::load(&state)? == Some(link),
            configured: onod::config::file(&state).try_exists()?,
        })
    })();
    fs::remove_dir_all(root)?;
    result
}

fn main() -> Result<ExitCode, Failure> {
    let mut words = env::args_os().skip(1);
    let mode = words.next();
    if mode.as_deref() == Some(std::ffi::OsStr::new("link")) {
        let approvals = approvals(&env::current_dir()?)?;
        let outcome = link::run_with(args::Args::new(words), &approvals);
        return Ok(outcome.unwrap_or_else(|error| {
            eprintln!("{error}");
            ExitCode::FAILURE
        }));
    }
    let always_asks = mode.as_deref() == Some(std::ffi::OsStr::new("--always-asks"));
    for line in io::stdin().lock().lines() {
        let state = match serde_json::from_str(&line?)? {
            Request::Reset => Observation::default(),
            Request::Step { action } => attempt(&action, always_asks)?,
            Request::Quit => break,
        };
        println!("{}", serde_json::json!({"outcome": "took", "state": state}));
    }
    Ok(ExitCode::SUCCESS)
}
