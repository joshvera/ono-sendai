//! `ono mcp report`, the stdio MCP server `ono_report` with the one tool `report_status` (RFD
//! 0013). A harness starts it beside its agent, and it lives as long as that.
//!
//! It decides nothing: onod finds out who calls and of which turn. Each call has a connection
//! of its own, whose end tells onod that nobody waits for it any more. So a call that was
//! abandoned never counts for the turn after it, and nothing is sent a second time from here.
use crate::{Outcome, args::Args, config::State};
use ono_harnesses::{event::ReportState, report};
use onod::{
    ipc::{self, Receiver, Request, Response},
    report::{MOST, Mark, Summary},
};
use serde::{Deserialize, Serialize, de::IgnoredAny};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fmt::Display,
    io::{self, BufRead, Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    path::PathBuf,
    process::ExitCode,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

const USAGE: &str = "\
usage: ono mcp report [--check-caller]

The MCP server ono_report, through which an agent reports how its turn went. A
harness starts it for its agent and talks to it over standard input and output. It
is not for people: onod takes a report only from what the agent of a tab has started
itself, and as that agent's.

With --check-caller it answers a hook of Claude Code before such a report, and
refuses it to subagents that use the tool.";

/// The newest first. Which one is spoken makes no difference to what is said here.
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// onod reads the tab meanwhile, which takes it less than a second.
const TIMEOUT: Duration = Duration::from_secs(5);
/// In bytes. What this passes on to onod is no longer than the message it came in.
const LONGEST: u64 = ipc::MAX_MESSAGE / 2;
const TOOL: &str = "report_status";
const DESCRIPTION: &str = "\
Tell whoever supervises you how your current turn went. Call it at the end of the turn, before \
your last message. `done`: your part of the task is finished, and you need nothing more from \
your tab: no job that still runs, no answer that you wait for. `blocked`: you cannot go on \
until somebody helps or decides. `failed`: you tried, and it did not work. The summary is one \
line of at most 300 characters that says what matters most. Nobody answers it. A later report \
in the same turn replaces the earlier one. Only the main agent reports: never call this as a \
subagent.";

// JSON-RPC's own numbers.
const PARSE_ERROR: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;

/// Each job has a small server of its own, so that an agent gets no more tools than it needs.
/// They differ only in what is here and in what `Server::call` does.
#[derive(Debug, Clone, Copy)]
enum Tools {
    Report,
}
impl Tools {
    /// `word` stands in the files of harnesses, so it stays what it is.
    fn named(word: &str) -> Option<Self> {
        match word {
            "report" => Some(Self::Report),
            _ => None,
        }
    }
    fn server(self) -> &'static str {
        match self {
            Self::Report => report::SERVER,
        }
    }
    fn list(self) -> Value {
        match self {
            Self::Report => json!([{
                "name": TOOL,
                "description": DESCRIPTION,
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "state": {"type": "string", "enum": ["done", "blocked", "failed"]},
                        "summary": {"type": "string", "description": "At most 300 characters"},
                    },
                    "required": ["state", "summary"],
                    "additionalProperties": false,
                },
            }]),
        }
    }
}

pub fn run(mut args: Args) -> Outcome {
    if args.help(USAGE) {
        return Ok(ExitCode::SUCCESS);
    }
    let word = args.next_word();
    let tools = word.as_deref().and_then(Tools::named).ok_or(USAGE)?;
    if args.flag(report::CHECK_CALLER) {
        args.done()?;
        return check_caller();
    }
    // Only a hint about where to ask. onod checks who is asking.
    let socket = match std::env::var_os(ipc::SOCKET_VARIABLE).filter(|v| !v.is_empty()) {
        Some(socket) => PathBuf::from(socket),
        None => ipc::socket(&State::from(&mut args)?.0),
    };
    args.done()?;
    let server = Arc::new(Server {
        tools,
        socket,
        output: Mutex::new(io::stdout()),
        calls: Mutex::new(Calls::default()),
    });
    let heard = listen(&server);
    server.calls().waiting.iter_mut().for_each(Waiting::cancel);
    heard.map_err(|e| format!("standard input: {e}"))?;
    Ok(ExitCode::SUCCESS)
}

/// Any failure blocks the call.
fn check_caller() -> Outcome {
    let mut payload = Vec::new();
    let mut input = io::stdin().take(LONGEST);
    input.read_to_end(&mut payload).map_err(|e| e.to_string())?;
    if let Some(refusal) = report::check_caller(&payload)? {
        println!("{refusal}");
    }
    Ok(ExitCode::SUCCESS)
}

/// Until the harness closes this end. Calls are answered beside it, since the harness can
/// cancel one that waits.
fn listen(server: &Arc<Server>) -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut line = Vec::new();
    loop {
        line.clear();
        let mut start = input.by_ref().take(LONGEST);
        if start.read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        if start.limit() == 0 && !line.ends_with(b"\n") {
            let why = format!("a message has at most {LONGEST} bytes");
            server.say(None, Said::error(INVALID_REQUEST, why));
            input.skip_until(b'\n')?;
        } else if !line.trim_ascii().is_empty() {
            server.hear(&line);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
enum RequestId {
    Number(serde_json::Number),
    Text(String),
}

/// A request, or a notification if it has no ID. Answers come here too, though nothing asks.
#[derive(Deserialize)]
struct Message {
    id: Option<RequestId>,
    method: Option<String>,
    #[serde(default)]
    params: Value,
}
#[derive(Deserialize)]
struct Initialize {
    #[serde(rename = "protocolVersion")]
    version: String,
}
#[derive(Deserialize)]
struct Cancelled {
    #[serde(rename = "requestId")]
    id: RequestId,
}
#[derive(Deserialize)]
struct Call {
    name: String,
    #[serde(default)]
    arguments: Value,
    /// What the harness has put beside the call. Only which marks there are counts.
    #[serde(rename = "_meta")]
    meta: Option<BTreeMap<String, IgnoredAny>>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    state: ReportState,
    summary: String,
}

#[derive(Serialize)]
struct Answer<'a> {
    jsonrpc: &'static str,
    id: Option<&'a RequestId>,
    #[serde(flatten)]
    outcome: Said,
}
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Said {
    Result(Value),
    Error { code: i32, message: String },
}
impl Said {
    /// What the model reads.
    fn tool(result: Result<String, String>) -> Self {
        let is_error = result.is_err();
        let text = result.unwrap_or_else(|why| why);
        let content = [json!({"type": "text", "text": text})];
        Self::Result(json!({"content": content, "isError": is_error}))
    }
    /// onod was not asked. The model can call again.
    fn refused(why: impl Display) -> Self {
        Self::tool(Err(format!("Not reported: {why}.")))
    }
    fn error(code: i32, message: impl Into<String>) -> Self {
        let message = message.into();
        Self::Error { code, message }
    }
}

/// A call, until its own thread is done with it.
struct Waiting {
    /// No other call has it, so this is what the thread goes by.
    number: u64,
    /// The harness goes by this. None once the call is cancelled: from then on the harness can
    /// give the same ID to another call.
    id: Option<RequestId>,
    /// None as long as it has none, and again once the call is cancelled.
    connection: Option<UnixStream>,
}
impl Waiting {
    fn has(&self, id: &RequestId) -> bool {
        self.id.as_ref() == Some(id)
    }
    /// Closes its connection at once, whatever its own thread is waiting for.
    fn cancel(&mut self) {
        self.id = None;
        if let Some(stream) = self.connection.take() {
            // Not only this copy of it. If onod has closed it already, that is as good.
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

/// One for each thread, also for those of cancelled calls.
#[derive(Default)]
struct Calls {
    begun: u64,
    waiting: Vec<Waiting>,
}
impl Calls {
    /// The number of the new call, or the answer to it.
    fn begin(&mut self, id: &RequestId) -> Result<u64, Said> {
        if self.waiting.iter().any(|call| call.has(id)) {
            let twice = "a call with this ID is still running";
            return Err(Said::error(INVALID_REQUEST, twice));
        }
        if self.waiting.len() >= usize::from(MOST) {
            return Err(Said::refused(format!("{MOST} calls are waiting already")));
        }
        self.begun += 1;
        self.waiting.push(Waiting {
            number: self.begun,
            id: Some(id.clone()),
            connection: None,
        });
        Ok(self.begun)
    }
    /// False if the call was cancelled before it had a connection.
    fn connected(&mut self, number: u64, stream: UnixStream) -> bool {
        let mut calls = self.waiting.iter_mut();
        let call = calls.find(|call| call.number == number && call.id.is_some());
        call.map(|call| call.connection = Some(stream)).is_some()
    }
    fn cancel(&mut self, id: &RequestId) {
        if let Some(call) = self.waiting.iter_mut().find(|call| call.has(id)) {
            call.cancel();
        }
    }
    /// The ID to answer under. None if the call was cancelled.
    fn end(&mut self, number: u64) -> Option<RequestId> {
        let at = self.waiting.iter().position(|call| call.number == number)?;
        self.waiting.swap_remove(at).id
    }
}

struct Server {
    tools: Tools,
    socket: PathBuf,
    /// Whoever needs both takes this one first. The harness can be slow to read, and until it
    /// has, the calls can still be cancelled.
    output: Mutex<io::Stdout>,
    calls: Mutex<Calls>,
}

impl Server {
    fn calls(&self) -> MutexGuard<'_, Calls> {
        self.calls.lock().unwrap_or_else(PoisonError::into_inner)
    }
    fn output(&self) -> MutexGuard<'_, io::Stdout> {
        self.output.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn say(&self, id: Option<&RequestId>, outcome: Said) {
        write(&mut self.output(), id, outcome);
    }
    /// Answers a call, unless it is cancelled before its answer can be written.
    fn finish(&self, number: u64, result: Result<String, String>) {
        let mut output = self.output();
        let id = self.calls().end(number);
        if let Some(id) = id {
            write(&mut output, Some(&id), Said::tool(result));
        }
    }

    fn hear(self: &Arc<Self>, line: &[u8]) {
        let message: Message = match serde_json::from_slice(line) {
            Ok(message) => message,
            Err(error) => {
                let code = match error.is_data() {
                    true => INVALID_REQUEST,
                    false => PARSE_ERROR,
                };
                return self.say(None, Said::error(code, error.to_string()));
            }
        };
        match (message.id, message.method.as_deref()) {
            (Some(id), Some("tools/call")) => self.call(id, message.params),
            (Some(id), Some(method)) => {
                let outcome = answer(self.tools, method, message.params);
                self.say(Some(&id), outcome);
            }
            (None, Some("notifications/cancelled")) => {
                // One that cannot be read names no call.
                if let Ok(Cancelled { id }) = serde_json::from_value(message.params) {
                    self.calls().cancel(&id);
                }
            }
            _ => {}
        }
    }

    fn call(self: &Arc<Self>, id: RequestId, params: Value) {
        let call: Call = match serde_json::from_value(params) {
            Ok(call) => call,
            Err(error) => {
                return self.say(Some(&id), Said::error(INVALID_PARAMS, error.to_string()));
            }
        };
        match (self.tools, call.name.as_str()) {
            (Tools::Report, TOOL) => self.report(id, call),
            (_, unknown) => {
                let unknown = format!("there is no tool {unknown}");
                self.say(Some(&id), Said::error(INVALID_PARAMS, unknown));
            }
        }
    }

    fn report(self: &Arc<Self>, id: RequestId, call: Call) {
        let report: Report = match serde_json::from_value(call.arguments) {
            Ok(report) => report,
            Err(error) => return self.say(Some(&id), Said::refused(error)),
        };
        // onod looks for itself. But it hangs up on a message that is too long for it.
        let summary = match Summary::new(&report.summary) {
            Ok(summary) => summary,
            Err(bad) => return self.say(Some(&id), Said::refused(bad)),
        };
        let marks = call.meta.iter().flat_map(BTreeMap::keys);
        let request = Request::ReportStatus {
            state: report.state,
            summary: summary.as_str().to_owned(),
            marks: marks.filter_map(|key| Mark::of(key)).collect(),
        };
        let begun = self.calls().begin(&id);
        let number = match begun {
            Ok(number) => number,
            Err(refusal) => return self.say(Some(&id), refusal),
        };
        let server = Arc::clone(self);
        thread::spawn(move || {
            let result = server.ask(number, &request);
            server.finish(number, result);
        });
    }

    fn ask(&self, number: u64, request: &Request) -> Result<String, String> {
        let deadline = Instant::now() + TIMEOUT;
        let unreachable = |e: io::Error| {
            format!(
                "Not reported: onod does not answer at {} ({e}). Go on without it.",
                self.socket.display()
            )
        };
        let stream = UnixStream::connect(&self.socket).map_err(unreachable)?;
        let held = stream.try_clone().map_err(unreachable)?;
        if !self.calls().connected(number, held) {
            return Err("cancelled".into());
        }
        let exchange = || -> io::Result<Option<Response>> {
            stream.set_write_timeout(Some(TIMEOUT))?;
            ipc::send(&stream, request)?;
            // A timeout of zero is an error, and would mean none.
            let left = deadline.saturating_duration_since(Instant::now());
            stream.set_read_timeout(Some(left.max(Duration::from_millis(1))))?;
            Receiver::new(&stream).receive()
        };
        let answer = exchange();
        // Nobody waits for onod any more, though the harness may have to wait for this.
        let _ = stream.shutdown(Shutdown::Both);
        match answer {
            Ok(Some(Response::Done)) => Ok("Reported. Your turn goes on until you end it.".into()),
            Ok(Some(Response::Error { message })) => Err(format!("Not reported: {message}.")),
            Ok(Some(_)) => Err("onod gave an answer that does not belong to a report.".into()),
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                Err(format!(
                    "onod did not answer within {} seconds, so it is not known whether the report was taken. Calling again does no harm.",
                    TIMEOUT.as_secs()
                ))
            }
            // An older one hangs up on a request that it does not know.
            Ok(None) | Err(_) => Err(
                "onod hung up without an answer, so the report was probably not taken. If this happens again, it is too old for reports: a person has to run `ono daemon restart`."
                    .into(),
            ),
        }
    }
}

fn write(output: &mut io::Stdout, id: Option<&RequestId>, outcome: Said) {
    let answer = Answer {
        jsonrpc: "2.0",
        id,
        outcome,
    };
    let Ok(mut line) = serde_json::to_vec(&answer) else {
        return;
    };
    line.push(b'\n');
    // A harness that has stopped listening closes the input too.
    let _ = output.write_all(&line).and_then(|()| output.flush());
}

fn answer(tools: Tools, method: &str, params: Value) -> Said {
    match method {
        "initialize" => {
            let asked = serde_json::from_value(params).map(|Initialize { version }| version);
            let version = VERSIONS
                .into_iter()
                .find(|known| asked.as_ref().is_ok_and(|asked| asked == known))
                .unwrap_or(VERSIONS[0]);
            Said::Result(json!({
                "protocolVersion": version,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": tools.server(), "version": env!("CARGO_PKG_VERSION")},
            }))
        }
        "ping" => Said::Result(json!({})),
        "tools/list" => Said::Result(json!({"tools": tools.list()})),
        // Some harnesses ask for `server/discover` first, and go on after this.
        other => Said::error(METHOD_NOT_FOUND, format!("there is no method {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    /// The first call's thread comes last here, which it rarely does by itself.
    #[test]
    fn a_cancelled_call_leaves_the_next_one_with_its_id_as_it_is() {
        let id = RequestId::Text("the same".into());
        let mut calls = Calls::default();
        let first = calls.begin(&id).ok().unwrap();
        calls.cancel(&id);
        let next = calls.begin(&id).ok().unwrap();
        let (connection, mut onod) = UnixStream::pair().unwrap();
        assert!(calls.connected(next, connection));

        let (late, _onod) = UnixStream::pair().unwrap();
        assert!(!calls.connected(first, late));
        assert_eq!(calls.end(first), None);
        // It is the next call's connection that this one closes.
        onod.set_nonblocking(true).unwrap();
        assert!(onod.read(&mut [0]).is_err());
        calls.cancel(&id);
        assert_eq!(onod.read(&mut [0]).unwrap(), 0);
        assert_eq!(calls.end(next), None);
    }
}
