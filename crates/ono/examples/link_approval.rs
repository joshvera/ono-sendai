//! Drive the two ways to store a worker link without invoking sudo.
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
    fs,
    io::{self, BufRead},
    os::unix::fs::MetadataExt,
    process::ExitCode,
};

type Outcome = Result<ExitCode, String>;
type Failure = Box<dyn std::error::Error>;

// Even a regression in the approval check must not run sudo.
mod admin {
    pub(crate) use crate::commands::{quoted, write};

    pub fn sudo_asks() -> Result<bool, String> {
        Err("unexpected password probe".into())
    }

    pub fn sudo(_: &[String]) -> Result<(), String> {
        Err("unexpected approval request".into())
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
    refused: bool,
    printed: bool,
    stored: bool,
    configured: bool,
}

fn attempt(action: &str, always_asks: bool) -> Result<Observation, Failure> {
    let (asks, earlier) = match action {
        "Link::print" => (true, false),
        "Link::reuse" => (true, true),
        "Link::passwordless_print" => (false, false),
        "Link::passwordless_reuse" => (false, true),
        _ => return Err(format!("unknown action {action}").into()),
    };
    let root = std::env::temp_dir().join(format!("ono-link-drive-{}", std::process::id()));
    fs::create_dir(&root)?;
    let result = (|| -> Result<Observation, Failure> {
        let state = config::State(root.join("state"));
        let approvals = Approvals::at(root.join("approval.json"), fs::metadata(&root)?.uid());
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
        let result = link::store(
            &state,
            link.clone(),
            !earlier,
            &approvals,
            asks || always_asks,
        );
        let (refused, printed) = match result {
            Ok(text) => (false, text.contains("sudo -k ")),
            Err(error) if error.contains("asks for no password") => (true, false),
            Err(error) => return Err(error.into()),
        };
        Ok(Observation {
            asks,
            earlier: approvals.allow(&link),
            refused,
            printed,
            stored: Link::load(&state.0)? == Some(link),
            configured: onod::config::file(&state.0).try_exists()?,
        })
    })();
    fs::remove_dir_all(root)?;
    result
}

fn main() -> Result<(), Failure> {
    let always_asks = std::env::args().nth(1).as_deref() == Some("--always-asks");
    for line in io::stdin().lock().lines() {
        let state = match serde_json::from_str(&line?)? {
            Request::Reset => Observation::default(),
            Request::Step { action } => attempt(&action, always_asks)?,
            Request::Quit => break,
        };
        println!("{}", serde_json::json!({"outcome": "took", "state": state}));
    }
    Ok(())
}
