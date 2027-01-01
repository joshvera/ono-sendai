//! `ono mcp report` as a harness runs it: against an onod that a test scripts, and at the end
//! against the real one, below an agent that has a tab in Rex. `ono mcp handoff` is the same
//! server with other tools, so only what differs is here. `cloud.rs` has it with the real onod.
#![cfg(unix)]
mod support;

use ono_harnesses::event::{Harness, Lifecycle, ReportState};
use onod::{
    ipc::{self, Receiver, Request, Response},
    report::{MOST, Mark},
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc::{self, Receiver as Lines},
    },
    thread,
    time::{Duration, Instant},
};
use support::{ONO, Rig};

const LIMIT: Duration = Duration::from_secs(10);
const SUMMARY: &str = "No write access to the release bucket.";

/// `ono mcp report`, and the socket where it looks for onod.
struct Mcp {
    child: Child,
    input: Option<ChildStdin>,
    said: Lines<Value>,
    onod: UnixListener,
    socket: PathBuf,
}
impl Mcp {
    fn start() -> Self {
        Self::serving("report")
    }
    fn serving(job: &str) -> Self {
        let (mut mcp, output) = Self::unheard_of(job);
        let (tell, said) = mpsc::channel();
        thread::spawn(move || {
            for line in output.lines() {
                let line = serde_json::from_str(&line.unwrap()).unwrap();
                if tell.send(line).is_err() {
                    break;
                }
            }
        });
        mcp.said = said;
        mcp
    }
    /// It says nothing more once the pipe is full, until the test reads.
    fn unheard() -> (Self, BufReader<ChildStdout>) {
        Self::unheard_of("report")
    }
    fn unheard_of(job: &str) -> (Self, BufReader<ChildStdout>) {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        // A socket's path must be short.
        let (id, next) = (std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let socket = PathBuf::from(format!("/tmp/ono-mcp-{id}-{next}.sock"));
        let onod = UnixListener::bind(&socket).unwrap();
        onod.set_nonblocking(true).unwrap();
        let mut child = Command::new(ONO)
            .args(["mcp", job])
            .env("ONO_SOCKET", &socket)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let mcp = Self {
            input: child.stdin.take(),
            child,
            said: mpsc::channel().1,
            onod,
            socket,
        };
        (mcp, output)
    }

    fn write(&mut self, text: &str) {
        let input = self.input.as_mut().unwrap();
        input.write_all(text.as_bytes()).unwrap();
        input.flush().unwrap();
    }
    fn say(&mut self, message: &Value) {
        self.write(&format!("{message}\n"));
    }
    fn hear(&self) -> Value {
        self.said.recv_timeout(LIMIT).expect("an answer")
    }
    fn ask(&mut self, id: u32, method: &str, params: Value) -> Value {
        self.say(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let answer = self.hear();
        assert_eq!(
            (&answer["jsonrpc"], &answer["id"]),
            (&json!("2.0"), &json!(id))
        );
        answer
    }
    fn call(&mut self, id: u32, state: &str) {
        self.say(&call(id, state));
    }
    /// What the model reads as the answer to this call, and whether it is an error.
    fn told(&self, id: u32) -> (bool, String) {
        let answer = self.hear();
        assert_eq!(answer["id"], id, "{answer}");
        let result = &answer["result"];
        let text = result["content"][0]["text"].as_str().unwrap();
        (result["isError"].as_bool().unwrap(), text.to_owned())
    }

    /// The next connection to onod.
    fn accept(&self) -> UnixStream {
        let deadline = Instant::now() + LIMIT;
        loop {
            match self.onod.accept() {
                Ok((stream, _)) => {
                    stream.set_nonblocking(false).unwrap();
                    // macOS refuses this if the caller has gone already. Then no read waits.
                    let _ = stream.set_read_timeout(Some(LIMIT));
                    return stream;
                }
                Err(e) => assert!(Instant::now() < deadline, "nobody asks onod: {e}"),
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
    /// The connection of the call that says `done`. Any other is of a cancelled one.
    fn accept_done(&self) -> UnixStream {
        loop {
            let stream = self.accept();
            match asked(&stream) {
                Some((ReportState::Done, ..)) => return stream,
                Some(_) => assert!(hangs_up(&stream), "onod would think that it still waits"),
                None => {}
            }
        }
    }
    fn nobody_asks_onod(&self) {
        let error = self.onod.accept().unwrap_err();
        assert_eq!(error.kind(), ErrorKind::WouldBlock);
    }
}
impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        self.child.wait().unwrap();
        fs::remove_file(&self.socket).unwrap();
    }
}

fn call(id: u32, state: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {
        "name": "report_status", "arguments": {"state": state, "summary": SUMMARY},
    }})
}
fn cancel(id: u32) -> Value {
    json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": id}})
}

/// None if the caller has hung up before it said anything.
fn asked(stream: &UnixStream) -> Option<(ReportState, String, Vec<Mark>)> {
    match Receiver::new(stream).receive().unwrap()? {
        Request::ReportStatus {
            state,
            summary,
            marks,
        } => Some((state, summary, marks)),
        other => panic!("another request: {other:?}"),
    }
}
/// Waits for the end of the connection.
fn is_closed(mut stream: &UnixStream) -> bool {
    matches!(stream.read(&mut [0]), Ok(0))
}

/// Before its own five seconds are over.
fn hangs_up(stream: &UnixStream) -> bool {
    let start = Instant::now();
    is_closed(stream) && start.elapsed() < Duration::from_secs(2)
}

#[test]
fn a_harness_finds_the_one_tool_whichever_way_it_begins() {
    let mut mcp = Mcp::start();
    // Claude Code asks for this first, and takes the refusal for an older server.
    let refused = mcp.ask(1, "server/discover", json!({}));
    assert_eq!(refused["error"]["code"], -32601);
    for (id, asked, spoken) in [
        (2, "2025-06-18", "2025-06-18"),
        (3, "2099-01-01", "2025-11-25"),
    ] {
        let params = json!({"protocolVersion": asked, "capabilities": {}, "clientInfo": {}});
        let result = &mcp.ask(id, "initialize", params)["result"];
        assert_eq!(result["protocolVersion"], spoken);
        assert_eq!(result["capabilities"], json!({"tools": {}}));
        assert_eq!(result["serverInfo"]["name"], "ono_report");
    }
    mcp.say(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    assert_eq!(mcp.ask(4, "ping", Value::Null)["result"], json!({}));

    let tools = &mcp.ask(5, "tools/list", json!({}))["result"]["tools"];
    let [tool] = &tools.as_array().unwrap()[..] else {
        panic!("{tools}")
    };
    assert_eq!(tool["name"], "report_status");
    let schema = &tool["inputSchema"];
    assert_eq!(schema["required"], json!(["state", "summary"]));
    // Each state that it offers is one that onod knows.
    for state in schema["properties"]["state"]["enum"].as_array().unwrap() {
        serde_json::from_value::<ReportState>(state.clone()).unwrap();
    }
}

#[test]
fn what_cannot_be_read_is_answered_and_the_next_message_is_heard() {
    let mut mcp = Mcp::start();
    mcp.write("{\n");
    let answer = mcp.hear();
    assert_eq!(
        (&answer["error"]["code"], &answer["id"]),
        (&json!(-32700), &Value::Null)
    );
    mcp.write("\n[]\n");
    assert_eq!(mcp.hear()["error"]["code"], -32600);
    let other = json!({"name": "another", "arguments": {}});
    let answer = mcp.ask(1, "tools/call", other);
    assert_eq!(answer["error"]["code"], -32602);
    // The model has written these, so it reads why.
    for (arguments, why) in [
        (json!({"state": "finished", "summary": SUMMARY}), "finished"),
        (json!({"state": "done"}), "summary"),
        (
            json!({"state": "done", "summary": SUMMARY, "turn": "another"}),
            "turn",
        ),
        // onod would refuse this one too, if the message is not too long for it.
        (
            json!({"state": "done", "summary": "x".repeat(301)}),
            "the summary has 301 characters, and at most 300 are allowed",
        ),
    ] {
        let params = json!({"name": "report_status", "arguments": arguments});
        let result = &mcp.ask(2, "tools/call", params)["result"];
        assert_eq!(result["isError"], true, "{result}");
        let text = result["content"][0]["text"].as_str().unwrap();
        assert!(text.starts_with("Not reported: "), "{text}");
        assert!(text.contains(why), "{text}");
    }
    mcp.nobody_asks_onod();
}

#[test]
fn onod_hears_what_the_model_said_and_the_model_hears_what_onod_says() {
    let mut mcp = Mcp::start();
    let mut marked = call(1, "blocked");
    marked["params"]["_meta"] = json!({
        "antigravity.google/conversation_id": "one",
        "antigravity.google/parent_conversation_id": "two",
        "progressToken": 1,
    });
    mcp.say(&marked);
    let onod = mcp.accept();
    let (state, summary, marks) = asked(&onod).unwrap();
    assert_eq!((state, summary.as_str()), (ReportState::Blocked, SUMMARY));
    assert_eq!(marks, [Mark::Conversation, Mark::ParentConversation]);
    let message = "a subagent called this".to_owned();
    ipc::send(&onod, &Response::Error { message }).unwrap();
    let refused = "Not reported: a subagent called this.".to_owned();
    assert_eq!(mcp.told(1), (true, refused));

    // Each call has a connection of its own, and two can wait at once.
    let mut unmarked = call(2, "done");
    unmarked["params"]["_meta"] = Value::Null;
    mcp.say(&unmarked);
    let second = mcp.accept();
    mcp.call(3, "failed");
    let third = mcp.accept();
    assert_eq!(asked(&third).unwrap().0, ReportState::Failed);
    ipc::send(&third, &Response::Done).unwrap();
    assert!(!mcp.told(3).0);
    assert_eq!(asked(&second).unwrap().0, ReportState::Done);
    ipc::send(&second, &Response::Done).unwrap();
    assert!(!mcp.told(2).0);
}

/// Or onod would take the report for the turn after the one that was stopped.
#[test]
fn a_cancelled_call_closes_its_connection_and_the_next_call_works() {
    let mut mcp = Mcp::start();
    mcp.call(1, "blocked");
    let stopped = mcp.accept();
    assert_eq!(asked(&stopped).unwrap().0, ReportState::Blocked);
    mcp.say(&cancel(1));
    assert!(hangs_up(&stopped), "onod would think that it still waits");

    mcp.call(2, "done");
    let next = mcp.accept();
    assert_eq!(asked(&next).unwrap().0, ReportState::Done);
    ipc::send(&next, &Response::Done).unwrap();
    // The first answer that it gives: none belongs to the call that was cancelled.
    assert!(!mcp.told(2).0);
}

/// It may not have a connection yet.
#[test]
fn a_call_that_is_cancelled_at_once_leaves_nothing_open() {
    let mut mcp = Mcp::start();
    let next = call(2, "done");
    mcp.write(&format!("{}\n{}\n{next}\n", call(1, "blocked"), cancel(1)));
    let next = mcp.accept_done();
    ipc::send(&next, &Response::Done).unwrap();
    assert!(!mcp.told(2).0);
}

/// No harness should use an ID twice, and one could. The first call's thread can still be at
/// work then. Twenty rounds, since it depends on who is faster.
#[test]
fn a_cancelled_call_does_not_go_on_as_the_next_one_with_its_id() {
    let mut mcp = Mcp::start();
    for is_cancelled_too in [false, true].repeat(10) {
        let (first, next) = (call(1, "blocked"), call(1, "done"));
        mcp.write(&format!("{first}\n{}\n{next}\n", cancel(1)));
        let next = mcp.accept_done();
        if is_cancelled_too {
            mcp.say(&cancel(1));
            assert!(hangs_up(&next), "the first one's connection was closed");
        } else {
            ipc::send(&next, &Response::Done).unwrap();
            assert!(!mcp.told(1).0);
        }
    }
}

#[test]
fn a_cancelled_call_does_not_end_the_next_one_with_its_id() {
    let mut mcp = Mcp::start();
    for _ in 0..20 {
        mcp.call(1, "blocked");
        let stopped = mcp.accept();
        assert_eq!(asked(&stopped).unwrap().0, ReportState::Blocked);
        mcp.write(&format!("{}\n{}\n", cancel(1), call(1, "done")));
        let next = mcp.accept();
        let report = asked(&next).expect("the next call has its connection");
        assert_eq!(report.0, ReportState::Done);
        assert!(hangs_up(&stopped));
        ipc::send(&next, &Response::Done).unwrap();
        assert!(!mcp.told(1).0);
    }
}

/// An answer can wait for the one before it to be read, and its call be cancelled meanwhile.
#[test]
fn a_cancelled_call_does_not_answer_for_the_next_one_with_its_id() {
    let (mut mcp, mut output) = Mcp::unheard();
    let refuse = |onod: &UnixStream, message: String| {
        ipc::send(onod, &Response::Error { message }).unwrap();
    };
    mcp.call(1, "done");
    // Far more than a pipe holds.
    refuse(&mcp.accept_done(), "x".repeat(1 << 20));
    assert!(!output.fill_buf().unwrap().is_empty());

    mcp.call(2, "blocked");
    let stopped = mcp.accept();
    asked(&stopped).unwrap();
    refuse(&stopped, "the first".into());
    assert!(hangs_up(&stopped));
    mcp.write(&format!("{}\n{}\n", cancel(2), call(2, "done")));
    let next = mcp.accept_done();

    let mut hear = || -> Value {
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    };
    assert_eq!(hear()["id"], 1);
    refuse(&next, "the next".into());
    let answer = hear();
    assert_eq!(answer["id"], 2);
    let text = &answer["result"]["content"][0]["text"];
    assert_eq!(text, "Not reported: the next.");
}

/// More could not be taken of one turn. A call that is over makes room.
#[test]
fn only_so_many_calls_wait_at_once() {
    let mut mcp = Mcp::start();
    let most = u32::from(MOST);
    let waiting: Vec<_> = (1..=most)
        .map(|id| {
            mcp.call(id, "done");
            mcp.accept_done()
        })
        .collect();
    mcp.call(most + 1, "done");
    let (is_error, text) = mcp.told(most + 1);
    assert!(is_error && text.starts_with("Not reported: "), "{text}");
    mcp.nobody_asks_onod();

    ipc::send(&waiting[0], &Response::Done).unwrap();
    assert!(!mcp.told(1).0);
    mcp.call(most + 2, "done");
    ipc::send(&mcp.accept_done(), &Response::Done).unwrap();
    assert!(!mcp.told(most + 2).0);
}

/// It is not kept until it ends, which it may never do.
#[test]
fn a_message_that_is_too_long_is_refused_before_its_end() {
    let mut mcp = Mcp::start();
    mcp.write(&"x".repeat(9 << 20));
    let answer = mcp.hear();
    assert_eq!(
        (&answer["error"]["code"], &answer["id"]),
        (&json!(-32600), &Value::Null)
    );
    // Its end is no message, and the next one is.
    mcp.write(&format!("{}\n", call(1, "done")));
    assert_eq!(mcp.ask(2, "ping", Value::Null)["result"], json!({}));
    mcp.nobody_asks_onod();
}

#[test]
fn it_ends_with_its_input_and_takes_back_the_calls_that_wait() {
    // Keep the output occupied, just as in the cancellation test. Even if onod's
    // timeout expires while this test is descheduled, call 2 still waits to answer.
    let (mut mcp, mut output) = Mcp::unheard();
    mcp.call(1, "done");
    let long = Response::Error {
        message: "x".repeat(1 << 20),
    };
    ipc::send(&mcp.accept_done(), &long).unwrap();
    assert!(!output.fill_buf().unwrap().is_empty());

    mcp.call(2, "blocked");
    let onod = mcp.accept();
    assert_eq!(asked(&onod).unwrap().0, ReportState::Blocked);
    drop(mcp.input.take());
    assert!(is_closed(&onod));
    assert!(mcp.child.wait().unwrap().success());
    // At most the unfinished first answer. No response to the waiting call.
    let mut said = String::new();
    output.read_to_string(&mut said).unwrap();
    assert!(
        !said.contains('\n'),
        "no complete answer should have been sent"
    );
    assert!(
        said.contains(&"x".repeat(128)),
        "only call 1 had begun to answer"
    );
}

/// Nor is anything sent a second time, which could be another turn by then.
#[test]
fn without_an_answer_it_says_that_it_does_not_know() {
    let mut mcp = Mcp::start();
    let start = Instant::now();
    mcp.call(1, "blocked");
    let onod = mcp.accept();
    asked(&onod).unwrap();
    let (is_error, text) = mcp.told(1);
    assert!(start.elapsed() >= Duration::from_secs(4));
    assert!(is_error && text.contains("not known"), "{text}");
    assert!(is_closed(&onod));
    mcp.nobody_asks_onod();
}

#[test]
fn an_onod_that_hangs_up_or_is_not_there_is_named() {
    let mut mcp = Mcp::start();
    mcp.call(1, "done");
    let onod = mcp.accept();
    asked(&onod).unwrap();
    drop(onod);
    let (is_error, text) = mcp.told(1);
    assert!(is_error && text.contains("too old for reports"), "{text}");
    mcp.nobody_asks_onod();

    let away = mcp.socket.with_extension("away");
    fs::rename(&mcp.socket, &away).unwrap();
    mcp.call(2, "done");
    let (is_error, text) = mcp.told(2);
    fs::rename(&away, &mcp.socket).unwrap();
    assert!(is_error && text.contains("does not answer"), "{text}");
}

#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "requires Rex CLI")]
fn an_agent_in_a_tab_reports_and_a_script_below_a_shell_does_not() {
    let rig = Rig::scripted();
    let id = rig.open();
    rig.until_ready(&id);
    // onod has told the tab where it listens.
    let server = format!("{ONO} mcp report");
    let script = rig.file("server");
    fs::write(&script, format!("#!/bin/sh\n{server}\n:\n")).unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(rig.harness(), Harness::Claude);

    let answers = |count: usize| {
        rig.wait(&id, "the answer to a report", || {
            let said = fs::read_to_string(rig.file("reports.jsonl")).unwrap_or_default();
            let said: Vec<Value> = said.lines().flat_map(serde_json::from_str).collect();
            (said.len() == count).then_some(said)
        })
    };
    let reported = || -> Vec<_> {
        let events = rig.events(&id).into_iter();
        let report = events.filter(|e| matches!(e.event, Lifecycle::Reported { .. }));
        report.map(|e| e.event).collect()
    };
    let ended = |count: usize| {
        rig.wait(&id, "the turn to end", || {
            let events = rig.events(&id).into_iter();
            let ends = events.filter_map(|e| match e.event {
                Lifecycle::TurnEnded { turn, .. } => Some(turn),
                _ => None,
            });
            let ends: Vec<_> = ends.collect();
            (ends.len() == count && rig.session(&id, |s| s.gate_open())).then_some(ends)
        })
    };

    rig.say(&id, &format!("REPORT {}", script.display()));
    let result = &answers(1)[0]["result"];
    assert_eq!(result["isError"], true, "{result}");
    let why = result["content"][0]["text"].as_str().unwrap();
    assert!(why.contains("has not started this itself"), "{why}");
    ended(1);
    assert_eq!(reported(), []);

    rig.say(&id, &format!("REPORT {server}"));
    let result = &answers(2)[1]["result"];
    assert_eq!(result["isError"], false, "{result}");
    let turns = ended(2);
    let expected = Lifecycle::Reported {
        turn: turns[1].clone(),
        state: ReportState::Blocked,
        summary: SUMMARY.into(),
    };
    assert_eq!(reported(), [expected]);

    // A limit, and no rule: what takes the place of its shell cannot be told from the
    // harness's own server (RFD 0013, section 1).
    fs::write(&script, format!("#!/bin/sh\nexec {server}\n")).unwrap();
    rig.say(&id, &format!("REPORT {}", script.display()));
    let result = &answers(3)[2]["result"];
    assert_eq!(result["isError"], false, "{result}");
    ended(3);
    assert_eq!(reported().len(), 2);
}

// ─── ono mcp handoff ─────────────────────────────────────────────────────────

fn reads(id: u32, tool: &str, arguments: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {
        "name": tool, "arguments": arguments,
    }})
}

fn status_probe(mcp: &Mcp) -> UnixStream {
    let socket = mcp.accept();
    let request: Request = Receiver::new(&socket).receive().unwrap().unwrap();
    assert!(matches!(request, Request::Status), "{request:?}");
    socket
}

#[test]
fn a_daemon_without_the_inbox_is_only_asked_for_status() {
    let mut mcp = Mcp::serving("handoff");
    mcp.say(&reads(1, "inbox", json!({"role": "eng"})));
    // The response sent by an older release, before the capability field.
    let mut socket = status_probe(&mcp);
    writeln!(
        socket,
        "{}",
        json!({"type":"status","status":{
            "version":"0.1.0","pid":7,"rex":"example.sock","rex_error":null,"sessions":1
        }})
    )
    .unwrap();
    let (failed, why) = mcp.told(1);
    assert!(failed && why.contains("does not support"), "{why}");
    mcp.nobody_asks_onod();
}

#[test]
fn a_daemon_with_only_inbox_support_never_receives_a_record_request() {
    use ono_handoff::{
        names::{Digest, Role},
        record::{ContentRef, Contents},
    };
    use onod::handoff::records::Proposal;

    let note = ContentRef {
        locator: "notes/decision.md".try_into().unwrap(),
        sha256: Digest::of(b"rain"),
    };
    let proposal = Proposal {
        task: "rain".try_into().unwrap(),
        operation: "operation-rain".try_into().unwrap(),
        expected: None,
        next: Contents {
            owner: Role::Orchestrator,
            decision: note.clone(),
            acceptance: note,
            evidence: vec![],
            starts: vec![],
        },
    };
    let mut mcp = Mcp::serving("handoff");
    let mut call = reads(1, "record", serde_json::to_value(proposal).unwrap());
    call["params"]["_meta"] = json!({"claudecode/toolUseId": "call-A"});
    mcp.say(&call);
    // The previous daemon has no records capability field.
    let mut socket = status_probe(&mcp);
    writeln!(
        socket,
        "{}",
        json!({"type":"status","status":{
            "version":"0.1.0","pid":7,"rex":"example.sock","rex_error":null,"sessions":1,"inbox":true
        }})
    )
    .unwrap();
    let (failed, why) = mcp.told(1);
    assert!(
        failed && why.contains("does not support record writes"),
        "{why}"
    );
    mcp.nobody_asks_onod();
}

#[test]
fn an_unsigned_or_mixed_answer_never_reaches_onod_and_a_lost_write_is_uncertain() {
    use ono_harnesses::handoff::{Sign, Tool};
    let mut mcp = Mcp::serving("handoff");
    let digest = "a".repeat(64);
    let args = json!({"project":"forecast", "task":"rain", "operation":"check-work",
        "text":"Ran tests.", "offer":digest});
    mcp.say(&reads(1, "deliver", args.clone()));
    assert!(mcp.told(1).0);
    let meta = json!({"claudecode/toolUseId": "call-A"});
    let mut mixed = reads(
        2,
        "answer",
        json!({"project":"forecast", "task":"rain", "operation":"check-work",
        "text":"Thanks.", "challenges":[digest], "deliveries":[{"delivery":digest,"verdict":"taken"}]}),
    );
    mixed["params"]["_meta"] = meta.clone();
    mcp.say(&mixed);
    assert!(mcp.told(2).0);
    mcp.nobody_asks_onod();

    let mut call = reads(3, "deliver", args);
    call["params"]["_meta"] = meta;
    mcp.say(&call);
    ipc::send(
        &status_probe(&mcp),
        &Response::Status {
            status: ipc::DaemonStatus {
                inbox: true,
                records: true,
                version: "0.1.0".into(),
                pid: 7,
                rex: "example.sock".into(),
                rex_error: None,
                sessions: 1,
                worker: Default::default(),
            },
        },
    )
    .unwrap();
    let request = Receiver::new(&mcp.accept()).receive().unwrap().unwrap();
    let Request::InboxWrite { sign, entry } = request else {
        panic!("{request:?}")
    };
    assert_eq!(sign.tool, Tool::Deliver);
    assert_eq!(
        sign.sign,
        Sign::Claude {
            tool_use_id: "call-A".into()
        }
    );
    assert_eq!(entry.request().operation.as_str(), "check-work");
    assert_eq!(entry.request().text, "Ran tests.");
    let (failed, why) = mcp.told(3);
    assert!(failed && why.contains("same operation ID"), "{why}");
    mcp.nobody_asks_onod();
}

#[test]
fn a_role_call_can_name_neither_its_caller_nor_an_unrelated_tool_and_is_never_replayed() {
    let mut mcp = Mcp::serving("handoff");
    let change = ipc::RoleChange {
        name: ipc::RoleTool::ProjectsRole,
        arguments: serde_json::Map::from_iter([
            ("projectId".into(), json!("forecast")),
            ("role".into(), json!("build")),
            ("session".into(), json!("mac:next")),
        ]),
    };
    let mut claimed = json!(change);
    claimed["session"] = json!("boss");
    mcp.say(&reads(1, "change_role", claimed));
    assert!(mcp.told(1).0);
    mcp.say(&reads(
        2,
        "change_role",
        json!({"name": "agents_prompt", "arguments": {}}),
    ));
    assert!(mcp.told(2).0);
    mcp.nobody_asks_onod();
    for id in 3..=5 {
        mcp.say(&reads(id, "change_role", json!(change)));
        let socket = mcp.accept();
        let request: Request = Receiver::new(&socket).receive().unwrap().unwrap();
        let Request::ChangeRole { change: asked } = request else {
            panic!("{request:?}")
        };
        assert_eq!(asked, change);
        match id {
            3 => ipc::send(&socket, &Response::Done).unwrap(),
            4 => ipc::send(
                &socket,
                &Response::Error {
                    message: "forbidden".into(),
                },
            )
            .unwrap(),
            _ => drop(socket),
        }
        let (failed, text) = mcp.told(id);
        assert_eq!(failed, id != 3, "{text}");
        if id == 4 {
            assert_eq!(text, "forbidden");
        }
        if id == 5 {
            assert_eq!(text, ipc::ROLE_UNCERTAIN);
        }
    }
    mcp.nobody_asks_onod();
}

#[test]
fn role_change_rejects_missing_or_null_fields_and_preserves_uncertain_without_status_probe() {
    let mut mcp = Mcp::serving("handoff");
    for (id, bad) in [
        (1, json!({"arguments": {}})),
        (2, json!({"name": "projects_role"})),
        (3, json!({"name": null, "arguments": {}})),
        (4, json!({"name": "projects_role", "arguments": null})),
        (
            5,
            json!({"name": "projects_role", "arguments": {}, "host": "mac"}),
        ),
    ] {
        mcp.say(&reads(id, "change_role", bad));
        let (failed, text) = mcp.told(id);
        assert!(failed, "{id}: {text}");
        assert!(text.starts_with("Nothing was written."), "{id}: {text}");
    }
    mcp.nobody_asks_onod();

    // Valid call without `_meta` vouch sends `Request::ChangeRole` directly (no `Request::Status` probe).
    let change = json!({
        "name": "projects_orchestrate",
        "arguments": {"projectId": "forecast", "session": "mac:next"},
    });
    for (id, reply) in [
        (
            6,
            Some(Response::Error {
                message: ipc::ROLE_UNCERTAIN.into(),
            }),
        ),
        (7, Some(Response::NotApproved)),
    ] {
        mcp.say(&reads(id, "change_role", change.clone()));
        let socket = mcp.accept();
        let request: Request = Receiver::new(&socket).receive().unwrap().unwrap();
        assert!(
            matches!(request, Request::ChangeRole { .. }),
            "expected direct ChangeRole without Status probe, got {request:?}"
        );
        if let Some(reply) = reply {
            ipc::send(&socket, &reply).unwrap();
        }
        let (failed, text) = mcp.told(id);
        assert!(failed);
        assert_eq!(text, ipc::ROLE_UNCERTAIN, "{id}: {text}");
    }
    mcp.nobody_asks_onod();

    // When onod is absent, `change_role` returns a definite refusal ("Nothing was written.").
    std::fs::remove_file(&mcp.socket).unwrap();
    mcp.say(&reads(8, "change_role", change));
    let (failed, text) = mcp.told(8);
    std::fs::write(&mcp.socket, b"").unwrap();
    assert!(failed);
    assert!(
        text.starts_with("Nothing was written. Cannot reach onod"),
        "{text}"
    );
}

#[test]
fn the_server_for_handoffs_separates_reads_from_writes() {
    let mut mcp = Mcp::serving("handoff");
    let params = json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {}});
    let result = &mcp.ask(1, "initialize", params)["result"];
    assert_eq!(result["serverInfo"]["name"], "ono_handoff");
    let tools = mcp.ask(2, "tools/list", json!({}))["result"]["tools"].clone();
    let tools = tools.as_array().unwrap();
    let names: Vec<_> = tools.iter().map(|tool| &tool["name"]).collect();
    assert_eq!(
        names,
        [
            "status",
            "pending",
            "inbox",
            "read",
            "record",
            "offer",
            "accept",
            "decline",
            "result",
            "close",
            "challenge",
            "answer",
            "deliver",
            "change_role"
        ]
    );
    let change = tools.last().unwrap();
    assert_eq!(change["annotations"]["readOnlyHint"], false);
    assert_eq!(
        change["inputSchema"]["required"],
        json!(["name", "arguments"])
    );
    for tool in &tools[4..tools.len() - 1] {
        assert_eq!(tool["annotations"]["readOnlyHint"], false);
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
        if tool["name"] == "record" {
            let start = &tool["inputSchema"]["properties"]["next"]["properties"]["starts"]["items"];
            let late = &start["properties"]["late"];
            let unclaimed = ono_handoff::record::Late { claimed: None };
            assert_eq!(
                serde_json::to_value(unclaimed).unwrap()["claimed"],
                Value::Null
            );
            assert_eq!(
                late["properties"]["claimed"]["oneOf"],
                json!([{"type":"integer","minimum":1},{"type":"null"}]),
                "keep the null claim shown by status without admitting revision zero"
            );
            assert_eq!(
                tool["inputSchema"]["required"],
                json!(["task", "operation", "expected", "next"])
            );
            continue;
        }
        for field in ["project", "operation", "task", "text"] {
            assert!(
                tool["inputSchema"]["required"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(field))
            );
        }
    }
    for tool in &tools[..4] {
        assert_eq!(tool["annotations"]["readOnlyHint"], true);
        let schema = &tool["inputSchema"];
        assert_eq!(schema["additionalProperties"], false);
        // The project is the caller's own, and no fact is taken from a caller.
        let properties = schema["properties"].as_object().unwrap().keys();
        assert!(
            properties
                .into_iter()
                .all(|name| ["task", "wakes", "role", "digest"].contains(&&**name))
        );
    }
    // Neither server has the tools of the other.
    mcp.say(&call(3, "done"));
    assert_eq!(mcp.hear()["error"]["code"], -32602);
    let mut report = Mcp::start();
    report.say(&reads(1, "pending", json!({})));
    assert_eq!(report.hear()["error"]["code"], -32602);
}

#[test]
fn a_read_passes_on_the_task_and_the_wakes_and_nothing_else() {
    let mut mcp = Mcp::serving("handoff");
    let record = "ab".repeat(32);
    let wake = json!({"revision": 2, "record": record});
    let of_task = json!({"task": "t", "revision": 2, "record": record});
    mcp.say(&reads(1, "status", json!({"task": "t", "wakes": [wake]})));
    match Receiver::new(&mcp.accept()).receive().unwrap().unwrap() {
        Request::HandoffStatus { task, wakes } => {
            assert_eq!((task.as_str(), wakes[0].revision.get()), ("t", 2));
            assert_eq!(wakes[0].record.as_str(), record);
        }
        other => panic!("{other:?}"),
    }
    assert!(mcp.told(1).0, "onod hung up");
    for (id, arguments, count) in [
        (2, json!({"wakes": [of_task]}), 1),
        (3, json!({}), 0),
        // Some harnesses send this if there are no arguments.
        (4, Value::Null, 0),
    ] {
        mcp.say(&reads(id, "pending", arguments));
        match Receiver::new(&mcp.accept()).receive().unwrap().unwrap() {
            Request::HandoffPending { wakes } => assert_eq!(wakes.len(), count),
            other => panic!("{other:?}"),
        }
        assert!(mcp.told(id).0, "onod hung up");
    }
    // A model that names a project, or says what it knows, is not left to think that it counted.
    for (tool, arguments, why) in [
        ("status", json!({}), "task"),
        ("status", json!({"task": "t", "project": "p"}), "project"),
        ("status", json!({"task": "t", "facts": []}), "facts"),
        ("status", json!({"task": "t", "wakes": [of_task]}), "task"),
        (
            "status",
            json!({"task": "t", "wakes": [{"revision": 0, "record": record}]}),
            "0",
        ),
        ("pending", json!({"wakes": [wake]}), "task"),
        ("pending", json!({"project": "p"}), "project"),
    ] {
        mcp.say(&reads(9, tool, arguments));
        let (is_error, text) = mcp.told(9);
        assert!(is_error && text.contains(why), "{text}");
        assert!(text.starts_with("Nothing was read: "), "{text}");
    }
    mcp.nobody_asks_onod();
}

/// Or a model could take an empty hand for an empty list.
#[test]
fn no_failure_of_a_read_says_that_nothing_is_open() {
    let mut mcp = Mcp::serving("handoff");
    let refused = |mcp: &Mcp, id: u32, why: &str| {
        let (is_error, text) = mcp.told(id);
        assert!(is_error && text.contains(why), "{text}");
        assert!(text.contains("says nothing about any task"), "{text}");
    };
    let asks = |mcp: &mut Mcp, id: u32| {
        mcp.say(&reads(id, "pending", json!({})));
        let onod = mcp.accept();
        Receiver::new(&onod).receive::<Request>().unwrap().unwrap();
        onod
    };
    let message = "the store is away".to_owned();
    ipc::send(&asks(&mut mcp, 1), &Response::Error { message }).unwrap();
    refused(&mcp, 1, "the store is away");
    ipc::send(&asks(&mut mcp, 2), &Response::Done).unwrap();
    refused(&mcp, 2, "does not belong to this call");
    drop(asks(&mut mcp, 3));
    refused(&mcp, 3, "too old for this tool");

    // onod can take longer for a read than for a report.
    let slow = asks(&mut mcp, 4);
    thread::sleep(Duration::from_secs(6));
    let message = "at last".to_owned();
    ipc::send(&slow, &Response::Error { message }).unwrap();
    refused(&mcp, 4, "at last");
}
