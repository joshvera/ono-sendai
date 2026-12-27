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
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const HOOK: &str = "ONO_TEST_LATE_HOOK";
/// Set if it gives up. Otherwise something kills it.
const GIVES_UP: &str = "ONO_TEST_HOOK_GIVES_UP";
/// Set if it waits for its answer, as a hook in time does.
const WAITS: &str = "ONO_TEST_HOOK_WAITS";
/// The program that `as_shared_daemon` starts the hook with.
const DAEMON: &str = "ONO_TEST_SHARED_DAEMON";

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
    if std::env::var_os(WAITS).is_some() {
        stream.set_read_timeout(Some(LIMIT)).unwrap();
        let _ = ipc::Receiver::new(&stream).receive::<ipc::Response>();
        return;
    }
    std::thread::sleep(Duration::from_millis(500));
    if std::env::var_os(GIVES_UP).is_some() {
        (&stream).write_all(b"{\"type\":\"gave_up\"}\n").unwrap();
    }
}

/// Stands in for the daemon that Codex tabs share, which runs the hooks of all of them: a
/// process named `codex` that is in no tab starts the hook. As a test it does nothing.
#[test]
fn as_shared_daemon() {
    let Ok(real) = std::env::var(DAEMON) else {
        return;
    };
    let mut hook = Command::new(real);
    let status = hook.args(["--exact", "as_hook"]).status().unwrap();
    assert!(status.success());
}

#[derive(Clone, Copy, PartialEq)]
enum End {
    GivesUp,
    Killed,
    /// It waits for its answer.
    InTime,
}

/// What `as_hook` is to say, and where.
fn said(machine: &Machine, harness: Harness, event: &str, prompt: &str) -> String {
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
    format!(
        "{}\n{}",
        socket.display(),
        serde_json::to_string(&request).unwrap()
    )
}

/// Runs the hook to its end: below this process, or below `codex`, a copy of this
/// program that stands in for the daemon that Codex tabs share.
fn run(said: String, end: End, codex: Option<&Path>) {
    let own = std::env::current_exe().unwrap();
    let mut hook = match codex {
        Some(codex) => {
            let mut daemon = Command::new(codex);
            daemon
                .args(["--exact", "as_shared_daemon"])
                .env(DAEMON, own);
            daemon
        }
        None => {
            let mut hook = Command::new(own);
            hook.args(["--exact", "as_hook"]);
            hook
        }
    };
    hook.env(HOOK, said);
    match end {
        End::GivesUp => hook.env(GIVES_UP, "1"),
        End::InTime => hook.env(WAITS, "1"),
        End::Killed => &mut hook,
    };
    let status = hook.stdout(Stdio::null()).status().unwrap();
    assert!(status.success());
}

/// Sends this hook while onod is busy, and returns once its process is gone.
fn late(machine: &Machine, harness: Harness, event: &str, prompt: &str, end: End) {
    late_from(machine, None, harness, event, prompt, end)
}

fn late_from(
    machine: &Machine,
    codex: Option<&Path>,
    harness: Harness,
    event: &str,
    prompt: &str,
    end: End,
) {
    let said = said(machine, harness, event, prompt);
    let daemon = machine.daemon.as_ref().unwrap();
    daemon
        .with(|_| {
            run(said, end, codex);
            Ok(())
        })
        .unwrap();
}

/// onod typed "a" into the tab of an agent that this process stands in for, and gave up.
fn machine() -> Machine {
    let agent = ProcessIdentity::of(std::process::id()).unwrap();
    machine_of(Harness::Claude, agent)
}

/// The same with this agent, which a person started.
fn machine_of(harness: Harness, agent: ProcessIdentity) -> Machine {
    let mut host = Host::with_agent(harness, Some(agent));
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

/// Codex runs the hooks of every tab in one daemon, and then only the marker says whose a
/// prompt is. A late one counts by it and changes nothing else: its conversation stays
/// tied to no tab, since it can have gone on in another one by then.
#[test]
fn a_late_prompt_from_the_daemon_that_codex_tabs_share_counts_and_ties_nothing() {
    // The tab's agent is another process, so the hook descends from no tab.
    let mut agent = Command::new("/bin/sleep").arg("60").spawn().unwrap();
    let machine = machine_of(Harness::Codex, ProcessIdentity::of(agent.id()).unwrap());
    let dir = short();
    let codex = dir.0.join("codex");
    std::fs::copy(std::env::current_exe().unwrap(), &codex).unwrap();
    let (codex, prompt) = (Some(codex.as_path()), "UserPromptSubmit");

    late_from(
        &machine,
        codex,
        Harness::Codex,
        prompt,
        &typed_text("a"),
        End::GivesUp,
    );
    let deadline = Instant::now() + LIMIT;
    while receipt(&machine) != Some(Receipt::Taken) {
        let journal = machine.journal();
        assert!(Instant::now() < deadline, "not taken: {journal}");
        std::thread::sleep(Duration::from_millis(20));
    }

    // A hook in time of that conversation, without a marker, still finds no tab.
    let before = machine.journal().len();
    let next = said(&machine, Harness::Codex, prompt, "a person's");
    run(next, End::InTime, codex);
    let untied = "no tab is tied to its conversation";
    let deadline = Instant::now() + LIMIT;
    while !machine.journal()[before..].contains(untied) {
        let journal = machine.journal();
        assert!(Instant::now() < deadline, "tied: {journal}");
        std::thread::sleep(Duration::from_millis(20));
    }
    agent.kill().unwrap();
    agent.wait().unwrap();
}
