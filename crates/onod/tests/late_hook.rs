//! A hook that onod gets to only after `ono hook` has given up and exited.
//! specs/late-hook.spock has the design, late_prompt.rs what a prompt then does.
mod common;
#[path = "common/machine.rs"]
mod machine;
use common::*;
use machine::*;
use ono_harnesses::event::*;
use ono_rex::Status;
use onod::{delivery::Receipt, ipc, names::Names, process::ProcessIdentity};
use std::{
    io::Write,
    os::unix::net::UnixStream,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const HOOK: &str = "ONO_TEST_LATE_HOOK";
/// Set if it gives up. Otherwise something kills it.
const GIVES_UP: &str = "ONO_TEST_HOOK_GIVES_UP";

/// Stands in for `ono hook`, in a process of its own: it says what happened and exits
/// without an answer. As a test it does nothing.
#[test]
fn as_hook() {
    let Ok(request) = std::env::var(HOOK) else {
        return;
    };
    let (socket, request) = request.split_once('\n').unwrap();
    let request: ipc::Request = serde_json::from_str(request).unwrap();
    let stream = UnixStream::connect(socket).unwrap();
    ipc::send(&stream, &request).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    if std::env::var_os(GIVES_UP).is_some() {
        (&stream).write_all(b"{\"type\":\"gave_up\"}\n").unwrap();
    }
}

#[derive(Clone, Copy, PartialEq)]
enum End {
    GivesUp,
    Killed,
}

/// Sends this hook while onod is busy, and returns once its process is gone.
fn late(machine: &Machine, harness: Harness, event: &str, prompt: &str, end: End) {
    let payload = serde_json::json!({
        "hook_event_name": event,
        "session_id": "0c5b2f0e-6a55-4f57-9d5c-1f0f4b3f9a11",
        "transcript_path": "/nowhere/projects/p/0c5b2f0e-6a55-4f57-9d5c-1f0f4b3f9a11.jsonl",
        "cwd": "/nowhere",
        "prompt": prompt,
    });
    let request = ipc::Request::Hook {
        harness,
        event: event.into(),
        payload: payload.to_string(),
    };
    let socket = ipc::socket(&machine.state());
    let said = format!(
        "{}\n{}",
        socket.display(),
        serde_json::to_string(&request).unwrap()
    );
    let daemon = machine.daemon.as_ref().unwrap();
    daemon
        .with(|_| {
            let mut hook = Command::new(std::env::current_exe()?);
            hook.args(["--exact", "as_hook"]).env(HOOK, said);
            if end == End::GivesUp {
                hook.env(GIVES_UP, "1");
            }
            let status = hook.stdout(Stdio::null()).status()?;
            assert!(status.success());
            Ok(())
        })
        .unwrap();
}

/// onod typed "a" into the tab of an agent that this process stands in for, and gave up.
fn machine() -> Machine {
    let agent = ProcessIdentity::of(std::process::id()).unwrap();
    let mut host = Host::with_agent(Harness::Claude, Some(agent));
    host.tab.reporter = Some(agent.pid);
    host.log.adopt("s", Names::adopted(None, None)).unwrap();
    host.report(Status::Idle);
    host.tab.swallows = true;
    assert_eq!(host.send("a"), busy(BusyState::Typing));
    host.tab.blind = true;
    host.seconds(20);
    assert_eq!(host.s().receipt(&key()), Some(Receipt::Abandoned));
    let mut machine = Machine::new(Some(host));
    machine.start();
    machine
}

fn receipt(machine: &Machine) -> Option<Receipt> {
    let daemon = machine.daemon.as_ref().unwrap();
    daemon
        .with(|engine| Ok(engine.log().session("s")?.receipt(&key())))
        .unwrap()
}

#[test]
fn the_hook_of_a_prompt_counts_although_its_process_is_gone() {
    let machine = machine();
    let ours = typed_text("a");
    late(
        &machine,
        Harness::Claude,
        "UserPromptSubmit",
        &ours,
        End::GivesUp,
    );
    let deadline = Instant::now() + LIMIT;
    while receipt(&machine) != Some(Receipt::Taken) {
        let journal = machine.journal();
        assert!(Instant::now() < deadline, "not taken: {journal}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// It tells of the past, and the tab may be in another turn by now.
#[test]
fn no_other_hook_counts_once_its_process_is_gone() {
    let ours = typed_text("a");
    let cases = [
        (
            Harness::Claude,
            "UserPromptSubmit",
            "a person's",
            End::GivesUp,
        ),
        (Harness::Claude, "Stop", "", End::GivesUp),
        // Esc kills it, and the text is back in the composer.
        (Harness::Claude, "UserPromptSubmit", &ours, End::Killed),
        // Another agent in the tab was given the text.
        (Harness::Codex, "UserPromptSubmit", &ours, End::GivesUp),
    ];
    let machine = machine();
    for (harness, event, prompt, end) in cases {
        let before = machine.journal().len();
        late(&machine, harness, event, prompt, end);
        let refused = format!("refused a {event} hook");
        let deadline = Instant::now() + LIMIT;
        while !machine.journal()[before..].contains(&refused) {
            let journal = machine.journal();
            assert!(Instant::now() < deadline, "{event} counts: {journal}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    assert_eq!(receipt(&machine), Some(Receipt::Abandoned));
}
