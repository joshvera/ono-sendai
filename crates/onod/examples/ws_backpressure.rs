//! Spock drive harness for `crates/onod/drive/ws-backpressure.spock`.
//! Exercises the worker's backpressure loop and interrupted reads.
use ono_harnesses::event::HostReport;
use onod::worker::{drive_say_with, read_message};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, BufRead, ErrorKind, Write},
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
use tungstenite::Error;

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct Harness {
    queued: usize,
    sent: usize,
    ws_buf: usize,
    tcp_free: usize,
    blocked: bool,
    closed_by_false_reset: bool,
}

impl Harness {
    fn new() -> Self {
        Self {
            queued: 4,
            sent: 0,
            ws_buf: 0,
            tcp_free: 1,
            blocked: false,
            closed_by_false_reset: false,
        }
    }

    fn temp_state() -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("onod-ws-bp-drive-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn view(&self) -> Value {
        json!({
            "queued": self.queued,
            "sent_order": self.sent,
            "ws_buf": self.ws_buf,
            "tcp_free": self.tcp_free,
            "blocked": self.blocked,
            "closed_by_false_reset": self.closed_by_false_reset,
        })
    }

    fn step(&mut self, action: &str) -> Result<bool, String> {
        let action = action.strip_prefix("WsDrive::").unwrap_or(action);
        match action {
            "interrupted_read" => {
                if self.closed_by_false_reset {
                    return Ok(false);
                }
                let mut errors = [
                    ErrorKind::Interrupted,
                    ErrorKind::Interrupted,
                    ErrorKind::WouldBlock,
                ]
                .into_iter();
                let result = read_message(|| {
                    Err(errors
                        .next()
                        .map_or(Error::ConnectionClosed, |kind| Error::Io(kind.into())))
                });
                self.closed_by_false_reset =
                    !matches!(result, Err(Error::Io(e)) if e.kind() == ErrorKind::WouldBlock);
                Ok(true)
            }
            "tcp_drain" => {
                if self.closed_by_false_reset || self.tcp_free >= 1 {
                    return Ok(false);
                }
                self.tcp_free += 1;
                self.blocked = false;
                Ok(true)
            }
            "say_step" => {
                if self.closed_by_false_reset
                    || self.blocked
                    || (self.queued == 0 && self.ws_buf == 0)
                {
                    return Ok(false);
                }
                let state = Self::temp_state();
                let msgs: Vec<HostReport> = (0..self.queued)
                    .map(|i| HostReport::ComposerRefusals {
                        host: "h".into(),
                        sessions: vec![format!("s{i}")],
                    })
                    .collect();

                let mut tcp_free = self.tcp_free;
                let mut ws_buf = self.ws_buf;
                let mut sent = 0usize;
                let mut saw_blocked = false;
                let mut false_reset = false;
                let res = drive_say_with(&state, msgs, |msg| match msg {
                    None => {
                        if ws_buf > 0 {
                            if tcp_free > 0 {
                                let drained = ws_buf.min(tcp_free);
                                ws_buf -= drained;
                                sent += drained;
                                tcp_free -= drained;
                                let blocked = ws_buf > 0;
                                saw_blocked |= blocked;
                                Ok(blocked)
                            } else {
                                saw_blocked = true;
                                Ok(true)
                            }
                        } else {
                            Ok(false)
                        }
                    }
                    Some(_text) => {
                        if saw_blocked {
                            // Mutated `say_with` ignored `blocked = true` and pushed another message
                            // while TCP was already full.
                            false_reset = true;
                            return Err("Connection reset while sending".into());
                        }
                        if tcp_free > 0 {
                            tcp_free -= 1;
                            sent += 1;
                            Ok(false)
                        } else {
                            ws_buf += 1;
                            saw_blocked = true;
                            Ok(true)
                        }
                    }
                });
                let _ = fs::remove_dir_all(&state);

                match res {
                    Ok((blocked, remaining)) => {
                        self.queued = remaining;
                        self.sent += sent;
                        self.ws_buf = ws_buf;
                        self.tcp_free = tcp_free;
                        self.blocked = blocked;
                        Ok(true)
                    }
                    Err(_) if false_reset => {
                        self.closed_by_false_reset = true;
                        Ok(true)
                    }
                    Err(e) => Err(e),
                }
            }
            other => Err(format!("unknown action: {other}")),
        }
    }
}

#[derive(Deserialize)]
struct Request {
    #[serde(default)]
    op: String,
    #[serde(default)]
    action: String,
}

fn main() -> io::Result<()> {
    let stdin = io::stdin();
    let mut stdout = io::stdout().lock();
    let mut harness = Harness::new();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let req: Request = serde_json::from_str(&line).map_err(io::Error::other)?;
        let reply = match req.op.as_str() {
            "init" | "reset" => {
                harness = Harness::new();
                json!({ "ok": true, "state": harness.view() })
            }
            "step" => match harness.step(&req.action) {
                Ok(enabled) => json!({ "ok": true, "enabled": enabled, "state": harness.view() }),
                Err(error) => json!({ "ok": false, "error": error }),
            },
            "state" => json!({ "ok": true, "state": harness.view() }),
            other => json!({ "ok": false, "error": format!("unknown op: {other}") }),
        };
        writeln!(stdout, "{}", serde_json::to_string(&reply).unwrap())?;
        stdout.flush()?;
    }
    Ok(())
}
