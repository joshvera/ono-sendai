//! `ono mcp`, the stdio MCP server with the one tool `report_status` (RFD 0013). A harness
//! starts it beside its agent, and it lives as long as that.
//!
//! It decides nothing: onod finds out who calls and of which turn. Each call has a connection
//! of its own, whose end tells onod that nobody waits for it any more. So a call that was
//! abandoned never counts for the turn after it, and nothing is sent a second time from here.
use crate::{Outcome, args::Args, config::State};
use ono_harnesses::event::ReportState;
use onod::{
    ipc::{self, Receiver, Request, Response},
    report::Mark,
};
use serde::{Deserialize, Serialize, de::IgnoredAny};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{self, BufRead, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    path::PathBuf,
    process::ExitCode,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

const USAGE: &str = "\
usage: ono mcp

The MCP server through which an agent reports how its turn went. A harness starts
it for its agent and talks to it over standard input and output. It is not for
people: onod takes reports only from the agent of a tab.";

/// The newest first. Which one is spoken makes no difference to what is said here.
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// onod reads the tab meanwhile, which takes it less than a second.
const TIMEOUT: Duration = Duration::from_secs(5);
const TOOL: &str = "report_status";
const DESCRIPTION: &str = "\
Tell whoever supervises you how your current turn went. Call it at the end of the turn, before \
your last message. `done`: what you were asked for is finished. `blocked`: you cannot go on \
until somebody helps or decides. `failed`: you tried, and it did not work. The summary is one \
line of at most 300 characters that says what matters most. It ends nothing and nobody answers \
it. A later report in the same turn replaces the earlier one. Only the main agent reports: \
never call this as a subagent.";

// JSON-RPC's own numbers.
const PARSE_ERROR: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;

pub fn run(mut args: Args) -> Outcome {
    if args.help(USAGE) {
        return Ok(ExitCode::SUCCESS);
    }
    // Only a hint about where to ask. onod checks who is asking.
    let socket = match std::env::var_os(ipc::SOCKET_VARIABLE).filter(|v| !v.is_empty()) {
        Some(socket) => PathBuf::from(socket),
        None => ipc::socket(&State::from(&mut args)?.0),
    };
    args.done()?;
    let server = Arc::new(Server {
        socket,
        output: Mutex::new(io::stdout()),
        calls: Mutex::new(Calls::default()),
    });
    let heard = listen(&server);
    server.calls().cancel_all();
    heard.map_err(|e| format!("standard input: {e}"))?;
    Ok(ExitCode::SUCCESS)
}

/// Until the harness closes this end. Calls are answered beside it, since the harness can
/// cancel one that waits.
fn listen(server: &Arc<Server>) -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut line = Vec::new();
    while input.read_until(b'\n', &mut line)? > 0 {
        if !line.trim_ascii().is_empty() {
            server.hear(&line);
        }
        line.clear();
    }
    Ok(())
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
    #[serde(default, rename = "_meta")]
    meta: BTreeMap<String, IgnoredAny>,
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
    fn error(code: i32, message: impl Into<String>) -> Self {
        let message = message.into();
        Self::Error { code, message }
    }
}

/// The calls without an answer yet, with their connections once they have one.
#[derive(Default)]
struct Calls(Vec<(RequestId, Option<UnixStream>)>);
impl Calls {
    fn is_pending(&self, id: &RequestId) -> bool {
        self.0.iter().any(|(pending, _)| pending == id)
    }
    /// False if the call was cancelled before it had a connection.
    fn connected(&mut self, id: &RequestId, stream: UnixStream) -> bool {
        let call = self.0.iter_mut().find(|(pending, _)| pending == id);
        call.map(|(_, connection)| *connection = Some(stream))
            .is_some()
    }
    /// Closes its connection at once, whatever its own thread is waiting for. False if there
    /// is no such call.
    fn end(&mut self, id: &RequestId) -> bool {
        let Some(at) = self.0.iter().position(|(pending, _)| pending == id) else {
            return false;
        };
        hang_up(self.0.swap_remove(at).1);
        true
    }
    fn cancel_all(&mut self) {
        for (_, connection) in self.0.drain(..) {
            hang_up(connection);
        }
    }
}
fn hang_up(connection: Option<UnixStream>) {
    if let Some(stream) = connection {
        // Not only this copy of it. If onod has closed it already, that is as good.
        let _ = stream.shutdown(Shutdown::Both);
    }
}

struct Server {
    socket: PathBuf,
    output: Mutex<io::Stdout>,
    calls: Mutex<Calls>,
}

impl Server {
    fn calls(&self) -> MutexGuard<'_, Calls> {
        self.calls.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn say(&self, id: Option<&RequestId>, outcome: Said) {
        let answer = Answer {
            jsonrpc: "2.0",
            id,
            outcome,
        };
        let Ok(mut line) = serde_json::to_vec(&answer) else {
            return;
        };
        line.push(b'\n');
        let mut output = self.output.lock().unwrap_or_else(PoisonError::into_inner);
        // A harness that has stopped listening closes the input too.
        let _ = output.write_all(&line).and_then(|()| output.flush());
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
                let outcome = answer(method, message.params);
                self.say(Some(&id), outcome);
            }
            (None, Some("notifications/cancelled")) => {
                // One that cannot be read names no call.
                if let Ok(Cancelled { id }) = serde_json::from_value(message.params) {
                    self.calls().end(&id);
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
        if call.name != TOOL {
            let unknown = format!("there is no tool {}", call.name);
            return self.say(Some(&id), Said::error(INVALID_PARAMS, unknown));
        }
        let report: Report = match serde_json::from_value(call.arguments) {
            Ok(report) => report,
            // The model can write another.
            Err(error) => {
                let why = format!("Not reported: {error}.");
                return self.say(Some(&id), Said::tool(Err(why)));
            }
        };
        let request = Request::ReportStatus {
            state: report.state,
            summary: report.summary,
            marks: call.meta.keys().filter_map(|key| Mark::of(key)).collect(),
        };
        {
            let mut calls = self.calls();
            if calls.is_pending(&id) {
                let twice = "a call with this ID is still running";
                drop(calls);
                return self.say(Some(&id), Said::error(INVALID_REQUEST, twice));
            }
            calls.0.push((id.clone(), None));
        }
        let server = Arc::clone(self);
        thread::spawn(move || {
            let result = server.ask(&id, &request);
            // Nobody waits for the answer to a call that was cancelled.
            if server.calls().end(&id) {
                server.say(Some(&id), Said::tool(result));
            }
        });
    }

    fn ask(&self, id: &RequestId, request: &Request) -> Result<String, String> {
        let deadline = Instant::now() + TIMEOUT;
        let unreachable = |e: io::Error| {
            format!(
                "Not reported: onod does not answer at {} ({e}). Go on without it.",
                self.socket.display()
            )
        };
        let stream = UnixStream::connect(&self.socket).map_err(unreachable)?;
        let held = stream.try_clone().map_err(unreachable)?;
        if !self.calls().connected(id, held) {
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
        match exchange() {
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

fn answer(method: &str, params: Value) -> Said {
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
                "serverInfo": {"name": "ono", "version": env!("CARGO_PKG_VERSION")},
            }))
        }
        "ping" => Said::Result(json!({})),
        "tools/list" => Said::Result(json!({"tools": [{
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
        }]})),
        // Some harnesses ask for `server/discover` first, and go on after this.
        other => Said::error(METHOD_NOT_FOUND, format!("there is no method {other}")),
    }
}
