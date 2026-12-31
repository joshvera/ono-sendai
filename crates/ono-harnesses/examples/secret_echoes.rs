//! The Echoes drive in specs/recalld.spock. The input order is Spock's.
//! Read every result back through the session redactor, including after a refill.
use ono_harnesses::history::redact::Secrets;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::BTreeSet,
    error::Error,
    io::{self, BufRead},
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
enum Example {
    AnotherLogin,
    AfterPort,
    HeaderValue,
    SureValue,
    TagName,
    BlockField,
}

const ECHOES: [(Example, &str); 4] = [
    (Example::AnotherLogin, "2026/@M3adowRain7"),
    (Example::AfterPort, "p1A2/b3C4"),
    (Example::HeaderValue, "r1V2e3R4\"s5T6u7V8"),
    (Example::SureValue, "orchardWind77!"),
];

const OLD: &str = "<ono-assignment revision=\"2\">\nYour current assignment in ono. It replaces any earlier one.\nRole: worker\nProject: Orchard\n</ono-assignment>";
const CURRENT: &str = "<ono-assignment nonce=\"abc123abc123abcd\" revision=\"3\">\nYour current assignment in ono. It replaces any earlier one.\nRole: worker\nProject: Garden\n</ono-assignment nonce=\"abc123abc123abcd\">";

#[derive(Default)]
struct Run {
    named: BTreeSet<Example>,
    secrets: Secrets,
}

impl Run {
    fn name(&mut self, example: Example) -> bool {
        if !self.named.insert(example) {
            return false;
        }
        let line = match example {
            Example::AnotherLogin => {
                json!({"text":"https://u:plain123@one.test/x,https://v:2026/@M3adowRain7@two.test/y"})
            }
            Example::AfterPort => {
                json!({"text":"https://one.test:8443/x,https://u:p1A2/b3C4@two.test/y"})
            }
            Example::HeaderValue => json!({"auth_header":"Bearer r1V2e3R4\"s5T6u7V8"}),
            Example::SureValue => json!({"password":"orchardWind77!"}),
            Example::TagName => {
                // Keep all 1,000 vague slots available for the fill action.
                self.secrets
                    .gather_line(r#"{"password":"abc123abc123abcd"}"#);
                json!({"password":"ono-assignment"})
            }
            Example::BlockField => json!({"key":OLD}),
        };
        self.secrets.gather_line(&line.to_string());
        true
    }

    fn full(&self) -> bool {
        self.secrets.redact_text("build-cache-item-0999") == "[REDACTED:named-secret]"
    }

    fn state(&self) -> serde_json::Value {
        let hidden = ECHOES
            .into_iter()
            .filter_map(|(example, value)| {
                let echo = json!({"text":value}).to_string();
                let out = self.secrets.redact_line(&echo);
                let exact = ["url-password", "authorization", "named-secret"]
                    .iter()
                    .any(|rule| out == json!({"text":format!("[REDACTED:{rule}]")}).to_string());
                exact.then_some(example)
            })
            .collect::<Vec<_>>();
        let entry = r#"{"customType":"ono-assignment"}"#;
        let tags = self.secrets.redact_text(CURRENT) == CURRENT
            && self.secrets.redact_line(entry) == entry;
        let field = json!({"key":OLD}).to_string();
        // Compare with the text writer so that damage from a tag echo
        // is distinguished from hiding the whole field.
        let plain = self.secrets.redact_text(OLD);
        let block = !self.named.contains(&Example::BlockField)
            || self.secrets.redact_line(&field) == json!({"key":plain.as_ref()}).to_string()
                && plain.contains("Role: worker");
        json!({"named":self.named, "hidden": hidden, "full":self.full(), "tags":tags, "block":block})
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Request {
    Reset,
    Step { action: String, args: Vec<Example> },
    Quit,
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut run = Run::default();
    for line in io::stdin().lock().lines() {
        let took = match serde_json::from_str(&line?)? {
            Request::Quit => break,
            Request::Reset => {
                run = Run::default();
                true
            }
            Request::Step { action, args } => match (action.as_str(), args.as_slice()) {
                ("Echoes::name", &[example]) => run.name(example),
                ("Echoes::fill", []) if !run.full() => {
                    for n in 0..1_000 {
                        run.secrets.gather_line(
                            &json!({"cache_key":format!("build-cache-item-{n:04}")}).to_string(),
                        );
                    }
                    true
                }
                ("Echoes::fill", []) => false,
                ("Echoes::again", []) => {
                    run = Run::default();
                    true
                }
                _ => return Err(format!("unknown action: {action}").into()),
            },
        };
        let outcome = if took { "took" } else { "refused" };
        println!("{}", json!({"outcome":outcome, "state":run.state()}));
    }
    Ok(())
}
