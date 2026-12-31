//! The adapter for the part `Session` of `specs/recalld.spock`. It writes each piece as a line
//! of JSON or as a long result, and has `Secrets` gather and redact them as `recalld` will.
//! No secret here is a real one.
use ono_harnesses::history::redact::Secrets;
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::{
    error::Error,
    io::{self, BufRead},
};

const PIECES: usize = 3;
/// `MOST_SECRETS` of the model, and what `Secrets` has room for.
const MOST: usize = 1;
const ROOM: usize = 1_000;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Value {
    Marked,
    Random,
    Phrase,
    Word,
    Placeholder,
}
impl Value {
    const ALL: [Self; 5] = [
        Self::Marked,
        Self::Random,
        Self::Phrase,
        Self::Word,
        Self::Placeholder,
    ];

    fn text(self) -> &'static str {
        match self {
            Self::Marked => "2026/Tr0ub4dor@part&xyz=1a2B3c4D",
            Self::Random => "k[9M2p4Q8w1](x2)",
            Self::Phrase => "correct-horse-battery-staple",
            Self::Word => "swordfishes",
            Self::Placeholder => "your-password-here",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Form {
    Assigned,
    InUrl,
    Repeated,
    CacheKey,
    Bare,
    Field,
    FieldName,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Kind {
    InLine,
    InResult,
}

#[derive(Clone, Copy, Serialize)]
struct Piece {
    value: Value,
    form: Form,
    kind: Kind,
}
impl Piece {
    /// The piece as it is written, with this for its value.
    fn with(self, value: &str) -> String {
        let text = match self.form {
            Form::Assigned => format!("$ export DB_PASSWORD={value} run\n\"é\""),
            Form::InUrl => format!("see\npostgres://svc.prod:{value}@db.test/x"),
            Form::Repeated if self.value == Value::Phrase => {
                format!("Cookie: sid={value}; Path=/\nso it is {value}.")
            }
            Form::Repeated if self.value == Value::Random => {
                format!("key={value}\nso it is {value}.")
            }
            Form::Repeated => format!("PASSWORD={value} run\nso it is {value}."),
            Form::CacheKey => format!("cache key: {value}"),
            Form::Bare => format!("https://git.test/org/repo/commit@main\n{value} here."),
            Form::Field if self.value == Value::Marked => {
                return json!({ "Authorization": format!("CustomScheme {value}"), "n": 1 })
                    .to_string();
            }
            Form::Field => {
                let name = match self.value {
                    Value::Word | Value::Phrase => "x-auth-token",
                    Value::Random => "credential",
                    _ => "password",
                };
                return json!({ "other": "items[0].getValue(42)", name: value, "z": "\n" })
                    .to_string();
            }
            Form::FieldName => return json!({ "a": [{ value: "\\" }] }).to_string(),
        };
        match self.kind {
            Kind::InLine => json!({ "type": "x", "text": text, "z": [null, "é\t"] }).to_string(),
            Kind::InResult => text,
        }
    }

    fn gather(self, secrets: &mut Secrets) {
        let written = self.with(self.value.text());
        match self.kind {
            Kind::InLine => secrets.gather_line(&written),
            Kind::InResult => secrets.gather_text(&written),
        };
    }

    /// Whether all of the value is gone and nothing else, or nothing at all.
    fn redacted(self, secrets: &Secrets) -> Seen {
        let written = self.with(self.value.text());
        let out = match self.kind {
            Kind::InLine => secrets.redact_line(&written),
            Kind::InResult => secrets.redact_text(&written),
        };
        let is_json = self.kind == Kind::InResult || serde_json::from_str::<Json>(&out).is_ok();
        let labels = ["named-secret", "url-password", "cookie", "authorization"]
            .map(|rule| format!("[REDACTED:{rule}]"));
        if !is_json {
            Seen::InPart
        } else if out == written {
            Seen::Whole
        } else if labels.iter().any(|label| out == self.with(label)) {
            Seen::Gone
        } else {
            Seen::InPart
        }
    }
}

#[derive(Clone, Copy, Serialize)]
enum Seen {
    Whole,
    Gone,
    InPart,
}

#[derive(Clone, Copy, Serialize)]
struct Copied {
    seen: Seen,
    of: usize,
}

#[derive(Serialize)]
struct Session {
    written: Vec<Piece>,
    record: Vec<Copied>,
    known: Vec<Value>,
    has_more: bool,
    #[serde(skip)]
    secrets: Option<Secrets>,
}

/// As full as the model's begins.
fn secrets() -> Secrets {
    let mut secrets = Secrets::new();
    for nth in 0..ROOM - MOST {
        let other = format!("q{nth}Zt{:x}Kw", (nth + 7) * 0x9e37_79b1);
        secrets.gather_line(&json!({ "password": other }).to_string());
    }
    secrets
}

impl Session {
    fn new() -> Self {
        Self {
            written: vec![],
            record: vec![],
            known: vec![],
            has_more: false,
            secrets: None,
        }
    }

    fn passes(&mut self) {
        let secrets = self.secrets.get_or_insert_with(secrets);
        for piece in &self.written {
            piece.gather(secrets);
            // Asks for it by a text in which nothing marks a value.
            for value in Value::ALL {
                let is_known = secrets.redact_text(value.text()) != value.text();
                if is_known && !self.known.contains(&value) {
                    self.known.push(value);
                }
            }
        }
        let of = self.written.len();
        for piece in &self.written[self.record.len()..] {
            let seen = piece.redacted(secrets);
            self.record.push(Copied { seen, of });
        }
        self.has_more = secrets.has_more();
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Request {
    Reset,
    Step { action: String, args: Json },
    Quit,
}

#[derive(Serialize)]
struct Reply<'a> {
    outcome: &'static str,
    state: &'a Session,
}

/// Whether the model has such a step now.
fn step(session: &mut Session, action: &str, args: Json) -> Result<bool, Box<dyn Error>> {
    match action {
        "Session::writes" => {
            let (value, form, kind) = serde_json::from_value(args)?;
            let is_only_in_json = matches!(form, Form::Field | Form::FieldName);
            if session.written.len() == PIECES || (kind == Kind::InResult && is_only_in_json) {
                return Ok(false);
            }
            session.written.push(Piece { value, form, kind });
        }
        "Session::passes" => {
            if session.record.len() == session.written.len() {
                return Ok(false);
            }
            session.passes();
        }
        "Session::restarts" => {
            session.secrets = None;
            session.known.clear();
            session.has_more = false;
        }
        _ => return Err(format!("unknown action: {action}").into()),
    }
    Ok(true)
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut session = Session::new();
    for line in io::stdin().lock().lines() {
        let outcome = match serde_json::from_str(&line?)? {
            Request::Quit => break,
            Request::Reset => {
                session = Session::new();
                "took"
            }
            Request::Step { action, args } => match step(&mut session, &action, args)? {
                true => "took",
                false => "refused",
            },
        };
        let state = &session;
        println!("{}", serde_json::to_string(&Reply { outcome, state })?);
    }
    Ok(())
}
