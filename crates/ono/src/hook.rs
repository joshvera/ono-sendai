//! `ono hook --harness NAME --event EVENT`, which the installed hooks run.
//!
//! It keeps nothing. Whatever goes wrong, it prints nothing and the agent goes on
//! as if it had no hook.
use crate::{args::Args, config};
use ono_harnesses::event::Harness;
use onod::{
    config as names,
    ipc::{self, LastWord, Receiver, Request, Response},
};
use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    process::ExitCode,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// onod answers within a second. The agent waits for this process.
const TIMEOUT: Duration = Duration::from_secs(3);
/// It has waited long enough by then.
const LAST_WORD: Duration = Duration::from_millis(100);

pub fn run(args: Args) -> ExitCode {
    let (harness, output) = answer(args);
    match output {
        Ok(output) => {
            let mut stdout = io::stdout();
            // A harness that has stopped listening is no error of ours.
            let _ = stdout.write_all(output.unwrap_or_default().as_bytes());
            let _ = stdout.flush();
            ExitCode::SUCCESS
        }
        // Pi's extension keeps asking for the assignment until a hook succeeds. The
        // others would show the failure to the person at every prompt.
        Err(_) if harness == Some(Harness::Pi) => ExitCode::FAILURE,
        Err(_) => ExitCode::SUCCESS,
    }
}

fn answer(mut args: Args) -> (Option<Harness>, Result<Option<String>, String>) {
    let harness = args
        .option("--harness")
        .ok()
        .flatten()
        .and_then(|name| names::harness(&name).ok());
    (harness, ask(harness, args))
}

fn ask(harness: Option<Harness>, mut args: Args) -> Result<Option<String>, String> {
    let harness = harness.ok_or("--harness is missing")?;
    let event = args.option("--event")?.ok_or("--event is missing")?;
    let mut payload = String::new();
    io::stdin()
        .take(ipc::MAX_MESSAGE / 2)
        .read_to_string(&mut payload)
        .map_err(|e| e.to_string())?;
    // Only a hint about where to ask. onod checks who is asking.
    let socket = match std::env::var_os(ipc::SOCKET_VARIABLE).filter(|v| !v.is_empty()) {
        Some(socket) => PathBuf::from(socket),
        None => ipc::socket(&config::State::from(&mut args)?.0),
    };
    let request = Request::Hook {
        harness,
        event,
        payload,
    };
    let exchange = || -> io::Result<Option<Response>> {
        let stream = UnixStream::connect(socket)?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        ipc::send(&stream, &request)?;
        let answer = Receiver::new(&stream).receive();
        if let Err(error) = &answer
            && matches!(
                error.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            )
        {
            // If that fails, onod takes this process for killed, and the prompt for lost.
            let _ = give_up(&stream);
        }
        answer
    };
    match exchange().map_err(|e| e.to_string())? {
        Some(Response::Hook { output }) => Ok(output),
        _ => Err("no answer".into()),
    }
}

/// The agent goes on as soon as this process exits, so whatever it does is later than this.
fn give_up(stream: &UnixStream) -> io::Result<()> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?;
    let at = u64::try_from(now.as_nanos()).map_err(io::Error::other)?;
    stream.set_write_timeout(Some(LAST_WORD))?;
    ipc::send(stream, &LastWord::GaveUp { at })
}
