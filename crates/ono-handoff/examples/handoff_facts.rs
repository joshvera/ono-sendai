//! Replays `specs/handoff-answers.spock`, and the part of `specs/handoff-recovery.spock` that needs no ono, against the real
//! `assess`, for `spock test`. With `assess` as its argument, it only answers `drive/recovery.mjs` and `drive/unconfirmed.mjs`,
//! which have the replies of the real ono.
//!
//! This is the world around a reader: a clock, who has the role, what the product has seen. What is `found` comes from the crate.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fs;
use std::io;

use ono_handoff::facts::{
    self, AboutPrompt, ActionFact, Assessment, Busy, ContentFact, Hold, MatchInPart, OnoFacts,
    ProductFacts, PromptFact, Reply, Why, WhyNoHolder, WorkFact, assess,
};
use ono_handoff::names::{Position, Revision, Timestamp};
use ono_handoff::record::{ContentRef, Contents, How, Record, Start, Task};
use ono_handoff::store::{Latest, Tip};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
enum Maybe<T> {
    None,
    Some(T),
}

impl<T> From<Option<T>> for Maybe<T> {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::None, Self::Some)
    }
}

type Time = u64;
/// In the specs.
const END_OF_ONE_LOOK: Time = 4;
const LATER: Timestamp = Timestamp(100);

#[derive(Clone, Copy, Debug, Serialize)]
struct Span {
    asked: Time,
    answered: Time,
}

fn span<T>(of: &facts::Observed<T>) -> Span {
    Span {
        asked: of.asked_at.0,
        answered: of.answered_at.0,
    }
}

fn seen<T>(fact: T, span: Span) -> facts::Observed<T> {
    facts::Observed {
        fact,
        asked_at: Timestamp(span.asked),
        answered_at: Timestamp(span.answered),
    }
}

// ─── What the product says, and the record ───────────────────────────────────

struct Product {
    content: facts::Observed<ContentFact>,
    start: Vec<facts::Observed<ActionFact>>,
}

impl Product {
    /// The contents match, whenever anybody asks.
    fn of(start: Vec<facts::Observed<ActionFact>>) -> Self {
        let content = facts::Observed {
            fact: ContentFact::Matches,
            asked_at: LATER,
            answered_at: LATER,
        };
        Self { content, start }
    }
}

impl ProductFacts for Product {
    fn content(&self, _: &Task, _: &ContentRef) -> facts::Observed<ContentFact> {
        self.content
    }
    fn start(&self, _: &Task, _: &Start) -> Vec<facts::Observed<ActionFact>> {
        self.start.clone()
    }
    fn work(&self, _: &Record) -> facts::Observed<WorkFact> {
        facts::Observed {
            fact: WorkFact::Unknown,
            asked_at: LATER,
            answered_at: LATER,
        }
    }
}

fn in_part() -> Result<ActionFact> {
    let part = MatchInPart::new(vec!["key".try_into()?], vec!["number".try_into()?]);
    Ok(ActionFact::Unknown(Why::MatchedInPart(
        part.ok_or("no match in part")?,
    )))
}

fn latest(project: &str, role: &str, starts: Vec<Start>, read_at: Time) -> Result<Latest> {
    let digest = || "0".repeat(64);
    let content = |name: &str| -> Result<ContentRef> {
        Ok(ContentRef {
            locator: name.try_into()?,
            sha256: digest().as_str().try_into()?,
        })
    };
    let task = Task {
        project: project.try_into()?,
        scope: "task".try_into()?,
    };
    let contents = Contents {
        owner: role.to_owned().try_into()?,
        decision: content("decision")?,
        acceptance: content("acceptance")?,
        evidence: vec![],
        starts,
    };
    Ok(Latest {
        record: Record::new(task, Revision::FIRST, None, contents)?,
        tip: Tip {
            revision: Revision::FIRST,
            record: digest().as_str().try_into()?,
            position: Position::try_from("position")?,
        },
        read_at: Timestamp(read_at),
    })
}

fn start(how: How) -> Result<Start> {
    Ok(Start {
        late: None,
        id: "s".try_into()?,
        against: Revision::FIRST,
        how,
    })
}

fn recorded(name: &str) -> Result<Value> {
    // A drive runs in the root of the repository.
    let file = format!("crates/ono-handoff/fixtures/falsifier/replies/{name}.json");
    let result: Value = serde_json::from_slice(&fs::read(file)?)?;
    Ok(result["structuredContent"].clone())
}

// ─── Who has the role ────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
enum Session {
    A,
    B,
}

impl Session {
    fn id(self) -> &'static str {
        match self {
            Self::A => "session-a",
            Self::B => "session-b",
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
struct AboutTheProject {
    asked: Time,
    read: Maybe<Maybe<Session>>,
    answered: Maybe<Time>,
}

#[derive(Clone, Copy, Debug, Serialize)]
struct AboutASession {
    of: Session,
    asked: Time,
    lives: Maybe<bool>,
    answered: Maybe<Time>,
}

#[derive(Clone, Copy, Debug, Serialize)]
struct Named {
    who: Maybe<Session>,
    span: Span,
}

#[derive(Serialize)]
struct Holder {
    clock: Time,
    holder: Maybe<Session>,
    live: BTreeSet<Session>,
    changes: u32,
    began: Maybe<Time>,
    project: Maybe<AboutTheProject>,
    session: Maybe<AboutASession>,
    found: Maybe<Named>,
}

impl Holder {
    fn new() -> Self {
        Self {
            clock: 0,
            holder: Maybe::Some(Session::A),
            live: [Session::A, Session::B].into(),
            changes: 0,
            began: Maybe::None,
            project: Maybe::None,
            session: Maybe::None,
            found: Maybe::None,
        }
    }

    /// The recorded answers of ono, with what is so here.
    fn ono(&self) -> Result<OnoFacts> {
        let mut ono = OnoFacts::default();
        if let Maybe::Some(AboutTheProject {
            asked,
            read: Maybe::Some(named),
            answered: Maybe::Some(answered),
        }) = self.project
        {
            let mut content = recorded("project")?;
            content["project"]["roleBindings"] = match named {
                Maybe::None => json!({}),
                Maybe::Some(session) => {
                    let mut seat = content["project"]["roleBindings"]["lead"].clone();
                    seat["id"] = json!(format!("h:{}", session.id()));
                    seat["sessionId"] = json!(session.id());
                    json!({ "lead": seat })
                }
            };
            ono.project = Some(Reply {
                asked_at: Timestamp(asked),
                answered_at: Timestamp(answered),
                content,
            });
        }
        if let Maybe::Some(AboutASession {
            of,
            asked,
            lives: Maybe::Some(lives),
            answered: Maybe::Some(answered),
        }) = self.session
        {
            let mut content = recorded("holder")?;
            content["agent"]["id"] = json!(format!("h:{}", of.id()));
            if !lives {
                content["agent"]["status"] = json!("unavailable");
            }
            ono.holder = Some(Reply {
                asked_at: Timestamp(asked),
                answered_at: Timestamp(answered),
                content,
            });
        }
        Ok(ono)
    }

    fn conclude(&mut self) -> Result<bool> {
        let Maybe::Some(began) = self.began else {
            return Ok(false);
        };
        let latest = latest("project-example", "lead", vec![], began)?;
        let found = assess(&latest, &self.ono()?, &Product::of(vec![]));
        let who = session_of(&found)?;
        let is_held = found.holds == [Hold::Holder];
        if is_held != (who == Maybe::None) {
            return Err(format!("{:?} with {:?}", found.holds, found.holder).into());
        }
        self.found = Maybe::Some(Named {
            who,
            span: span(&found.holder),
        });
        Ok(true)
    }
}

fn session_of(found: &Assessment) -> Result<Maybe<Session>> {
    Ok(match &found.holder.fact {
        facts::Holder::Session(session) => match session.as_str() {
            "h:session-a" => Maybe::Some(Session::A),
            "h:session-b" => Maybe::Some(Session::B),
            other => return Err(format!("nobody is called {other}").into()),
        },
        facts::Holder::Vacant | facts::Holder::Unknown(_) => Maybe::None,
    })
}

impl World for Holder {
    fn reset(_: u64) -> Self {
        Self::new()
    }

    fn act(&mut self, action: &str, args: Vec<Value>) -> Result<bool> {
        match action {
            "time_goes_on" => self.clock += 1,
            "role_moves" => {
                self.holder = one(args)?;
                self.changes += 1;
            }
            "session_ends" => {
                self.live.remove(&one(args)?);
                self.changes += 1;
            }
            "reader_begins" => self.began = Maybe::Some(self.clock),
            "ask_about_the_project" => {
                self.project = Maybe::Some(AboutTheProject {
                    asked: self.clock,
                    read: Maybe::None,
                    answered: Maybe::None,
                });
            }
            "the_project_is_read" => {
                let Maybe::Some(call) = &mut self.project else {
                    return Ok(false);
                };
                call.read = Maybe::Some(self.holder);
            }
            "the_project_is_answered" => {
                let Maybe::Some(call) = &mut self.project else {
                    return Ok(false);
                };
                call.answered = Maybe::Some(self.clock);
            }
            "ask_about_a_session" => {
                self.session = Maybe::Some(AboutASession {
                    of: one(args)?,
                    asked: self.clock,
                    lives: Maybe::None,
                    answered: Maybe::None,
                });
            }
            "the_session_is_read" => {
                let Maybe::Some(call) = &mut self.session else {
                    return Ok(false);
                };
                call.lives = Maybe::Some(self.live.contains(&call.of));
            }
            "the_session_is_answered" => {
                let Maybe::Some(call) = &mut self.session else {
                    return Ok(false);
                };
                call.answered = Maybe::Some(self.clock);
            }
            "conclude" => return self.conclude(),
            other => return Err(format!("unknown action {other}").into()),
        }
        Ok(true)
    }
}

// ─── One look ────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
enum Content {
    Matches,
    Differs,
    Missing,
}

#[derive(Clone, Copy, Debug, Serialize)]
enum Fact {
    Is(Content),
    HasBegun,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
enum Question {
    OfTheContent,
    OfTheAction,
}

#[derive(Clone, Copy, Debug, Serialize)]
enum Seen {
    NotYet,
    Nothing,
    Saw(Fact),
}

#[derive(Clone, Copy, Debug, Serialize)]
struct Case {
    content: Content,
    has_begun: bool,
}

#[derive(Clone, Copy, Debug, Serialize)]
struct Call {
    asked: Time,
    seen: Seen,
    answered: Maybe<Time>,
}

#[derive(Clone, Copy, Debug, Serialize)]
struct Observed {
    fact: Maybe<Fact>,
    span: Span,
}

#[derive(Serialize)]
struct Look {
    question: Question,
    clock: Time,
    now: Case,
    changes: u32,
    began: Maybe<Time>,
    call: Maybe<Call>,
    found: Maybe<Observed>,
    said: Vec<(Time, Maybe<Fact>)>,
}

fn content(fact: &ContentFact) -> Maybe<Fact> {
    match fact {
        ContentFact::Matches => Maybe::Some(Fact::Is(Content::Matches)),
        ContentFact::Differs => Maybe::Some(Fact::Is(Content::Differs)),
        ContentFact::Missing => Maybe::Some(Fact::Is(Content::Missing)),
        ContentFact::Unknown => Maybe::None,
    }
}

fn action(fact: &ActionFact) -> Result<Maybe<Fact>> {
    match fact {
        ActionFact::Started => Ok(Maybe::Some(Fact::HasBegun)),
        ActionFact::Unknown(_) => Ok(Maybe::None),
        ActionFact::NotStarted => Err("nobody said that".into()),
    }
}

impl Look {
    fn conclude(&mut self) -> Result<bool> {
        let Maybe::Some(began) = self.began else {
            return Ok(false);
        };
        let answer = match self.call {
            Maybe::Some(Call {
                asked,
                seen,
                answered: Maybe::Some(answered),
            }) => Some((seen, Span { asked, answered })),
            _ => None,
        };
        let mut product = Product::of(vec![]);
        // Without an answer in time, the product has only what it saw when nobody had asked yet.
        product.content = seen(
            ContentFact::Unknown,
            Span {
                asked: 0,
                answered: 0,
            },
        );
        if let Some((what, when)) = answer {
            match (self.question, what) {
                (Question::OfTheContent, Seen::Saw(Fact::Is(content))) => {
                    let fact = match content {
                        Content::Matches => ContentFact::Matches,
                        Content::Differs => ContentFact::Differs,
                        Content::Missing => ContentFact::Missing,
                    };
                    product.content = seen(fact, when);
                }
                (Question::OfTheContent, _) => product.content = seen(ContentFact::Unknown, when),
                (Question::OfTheAction, Seen::Saw(_)) => {
                    product.start = vec![seen(ActionFact::Started, when)];
                }
                (Question::OfTheAction, _) => {
                    product.start = vec![seen(ActionFact::Unknown(Why::NoEvidence), when)];
                }
            }
        }
        let how = How::Product {
            kind: "job".try_into()?,
            receipt: "receipt".try_into()?,
        };
        let latest = latest("project-example", "lead", vec![start(how)?], began)?;
        let found = assess(&latest, &OnoFacts::default(), &product);
        let moments = (0..=END_OF_ONE_LOOK).map(Timestamp);
        match self.question {
            Question::OfTheContent => {
                let state = found.contents.first().ok_or("no content")?;
                self.found = Maybe::Some(Observed {
                    fact: content(&state.fact),
                    span: span(state),
                });
                self.said = moments
                    .map(|at| (at.0, state.as_of(at).map_or(Maybe::None, content)))
                    .collect();
            }
            Question::OfTheAction => {
                let state = &found.starts.first().ok_or("no start")?.action;
                self.found = Maybe::Some(Observed {
                    fact: action(&state.fact)?,
                    span: span(state),
                });
                self.said = moments
                    .map(|at| Ok((at.0, state.as_of(at).map_or(Ok(Maybe::None), action)?)))
                    .collect::<Result<_>>()?;
            }
        }
        Ok(true)
    }
}

impl World for Look {
    fn reset(seed: u64) -> Self {
        let content = Content::Matches;
        Self {
            question: if seed.is_multiple_of(2) {
                Question::OfTheContent
            } else {
                Question::OfTheAction
            },
            clock: 0,
            now: Case {
                content,
                has_begun: false,
            },
            changes: 0,
            began: Maybe::None,
            call: Maybe::None,
            found: Maybe::None,
            said: (0..=END_OF_ONE_LOOK).map(|t| (t, Maybe::None)).collect(),
        }
    }

    fn act(&mut self, action: &str, args: Vec<Value>) -> Result<bool> {
        match action {
            "time_goes_on" => self.clock += 1,
            "the_content_changes" => {
                self.now.content = one(args)?;
                self.changes += 1;
            }
            "the_action_begins" => self.now.has_begun = true,
            "reader_begins" => self.began = Maybe::Some(self.clock),
            "ask" => {
                self.call = Maybe::Some(Call {
                    asked: self.clock,
                    seen: Seen::NotYet,
                    answered: Maybe::None,
                });
            }
            "it_is_read" => {
                let Maybe::Some(call) = &mut self.call else {
                    return Ok(false);
                };
                let fails: bool = one(args)?;
                call.seen = match self.question {
                    _ if fails => Seen::Nothing,
                    Question::OfTheContent => Seen::Saw(Fact::Is(self.now.content)),
                    Question::OfTheAction if self.now.has_begun => Seen::Saw(Fact::HasBegun),
                    Question::OfTheAction => Seen::Nothing,
                };
            }
            "it_is_answered" => {
                let Maybe::Some(call) = &mut self.call else {
                    return Ok(false);
                };
                call.answered = Maybe::Some(self.clock);
            }
            "conclude" => return self.conclude(),
            other => return Err(format!("unknown action {other}").into()),
        }
        Ok(true)
    }
}

// ─── Several looks at one action ─────────────────────────────────────────────

#[expect(clippy::enum_variant_names, reason = "as in the spec")]
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
enum Word {
    Begun,
    Never,
    InPart,
    NoWord,
}

#[derive(Clone, Copy, Debug, Serialize)]
struct Evidence {
    word: Word,
    span: Span,
    is_right: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
enum Which {
    First,
    Second,
    Third,
}

#[derive(Clone, Copy, Debug, Serialize)]
struct Asked {
    at: Time,
    evidence: Maybe<Evidence>,
}

#[derive(Clone, Copy, Debug, Serialize)]
enum Weighed {
    Started,
    NotStarted,
    Unclear,
}

#[derive(Serialize)]
struct Weighing {
    clock: Time,
    begun_at: Maybe<Time>,
    shut_out: bool,
    began: Maybe<Time>,
    looks: Vec<(Which, Maybe<Asked>)>,
    found: Maybe<Weighed>,
    span: Span,
    #[serde(skip)]
    is_turned: bool,
}

impl Weighing {
    fn conclude(&mut self) -> Result<bool> {
        let Maybe::Some(began) = self.began else {
            return Ok(false);
        };
        let mut evidence = Vec::new();
        for (_, look) in &self.looks {
            let Maybe::Some(Asked {
                evidence: Maybe::Some(said),
                ..
            }) = look
            else {
                continue;
            };
            let fact = match said.word {
                Word::Begun => ActionFact::Started,
                Word::Never => ActionFact::NotStarted,
                Word::InPart => in_part()?,
                Word::NoWord => ActionFact::Unknown(Why::NoEvidence),
            };
            evidence.push(seen(fact, said.span));
        }
        // The product can give them in any order.
        if self.is_turned {
            evidence.reverse();
        }
        let how = How::Product {
            kind: "job".try_into()?,
            receipt: "receipt".try_into()?,
        };
        let latest = latest("project-example", "lead", vec![start(how)?], began)?;
        let found = assess(&latest, &OnoFacts::default(), &Product::of(evidence));
        let state = &found.starts.first().ok_or("no start")?.action;
        let (weighed, when) = match state.fact {
            ActionFact::Started => (Weighed::Started, span(state)),
            ActionFact::NotStarted => (Weighed::NotStarted, span(state)),
            // The spec does not say which look an unknown one has its span and its reason from. tests/assess.rs does.
            ActionFact::Unknown(_) => (
                Weighed::Unclear,
                Span {
                    asked: began,
                    answered: began,
                },
            ),
        };
        self.found = Maybe::Some(weighed);
        self.span = when;
        Ok(true)
    }
}

impl World for Weighing {
    fn reset(seed: u64) -> Self {
        let looks = [Which::First, Which::Second, Which::Third];
        Self {
            clock: 0,
            begun_at: Maybe::None,
            shut_out: false,
            began: Maybe::None,
            looks: looks.map(|which| (which, Maybe::None)).into(),
            found: Maybe::None,
            span: Span {
                asked: 0,
                answered: 0,
            },
            is_turned: !seed.is_multiple_of(2),
        }
    }

    fn act(&mut self, action: &str, args: Vec<Value>) -> Result<bool> {
        match action {
            "time_goes_on" => self.clock += 1,
            "it_begins" => self.begun_at = Maybe::Some(self.clock),
            "the_product_shuts_it_out" => self.shut_out = true,
            "reader_begins" => self.began = Maybe::Some(self.clock),
            "the_product_looks" => {
                let which: Which = one(args)?;
                for (other, look) in &mut self.looks {
                    if *other == which {
                        *look = Maybe::Some(Asked {
                            at: self.clock,
                            evidence: Maybe::None,
                        });
                    }
                }
            }
            "the_product_answers" => {
                let (which, word, is_turned): (Which, Word, bool) = all(args)?;
                let is_right = match word {
                    Word::Begun => self.begun_at != Maybe::None,
                    Word::Never => self.shut_out,
                    Word::InPart | Word::NoWord => true,
                };
                for (other, look) in &mut self.looks {
                    let Maybe::Some(look) = look else { continue };
                    if *other != which {
                        continue;
                    }
                    let (asked, answered) = if is_turned {
                        (self.clock, look.at)
                    } else {
                        (look.at, self.clock)
                    };
                    look.evidence = Maybe::Some(Evidence {
                        word,
                        span: Span { asked, answered },
                        is_right,
                    });
                }
            }
            "conclude" => return self.conclude(),
            other => return Err(format!("unknown action {other}").into()),
        }
        Ok(true)
    }
}

// ─── What clears a start ─────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
enum WhatItSays {
    ItStarted,
    ItNeverStarts,
    InPartOnly,
    NothingFound,
    BothOfThem,
    NoAnswer,
    AnotherWhy,
}

impl WhatItSays {
    /// `other` is any reason that the spec has no name for.
    fn fact(self, other: Why) -> Result<ActionFact> {
        Ok(match self {
            Self::ItStarted => ActionFact::Started,
            Self::ItNeverStarts => ActionFact::NotStarted,
            Self::InPartOnly => in_part()?,
            Self::NothingFound => ActionFact::Unknown(Why::NoEvidence),
            Self::BothOfThem => ActionFact::Unknown(Why::Contradictory),
            Self::NoAnswer => ActionFact::Unknown(Why::NotAnswered),
            Self::AnotherWhy => ActionFact::Unknown(other),
        })
    }

    fn of(fact: &ActionFact) -> Self {
        match fact {
            ActionFact::Started => Self::ItStarted,
            ActionFact::NotStarted => Self::ItNeverStarts,
            ActionFact::Unknown(why) => match why {
                Why::MatchedInPart(_) => Self::InPartOnly,
                Why::NoEvidence => Self::NothingFound,
                Why::Contradictory => Self::BothOfThem,
                Why::NotAnswered => Self::NoAnswer,
                _ => Self::AnotherWhy,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
enum Behind {
    TakenPrompt,
    RefusedPrompt,
    CancelledPrompt,
    EndedTurn,
    OpenPrompt,
    ACreate,
    AJob,
}

#[derive(Clone, Copy, Debug, Serialize)]
struct ALook {
    fact: WhatItSays,
    span: Span,
}

#[derive(Clone, Copy, Debug, Serialize)]
struct Judged {
    result: ALook,
    is_clear: bool,
}

#[derive(Serialize)]
struct Clearing {
    behind: Behind,
    list: Vec<ALook>,
    found: Maybe<Judged>,
    /// Which of the replies that come to the same for the spec, and which of the reasons.
    #[serde(skip)]
    variant: usize,
}

impl Clearing {
    /// What ono says of the prompt: its state, the error, the delivery, and whether its session has ended.
    fn replies(&self) -> &'static [(&'static str, Option<&'static str>, &'static str, bool)] {
        match self.behind {
            Behind::TakenPrompt => &[
                ("running", None, "followUp", false),
                ("completed", None, "turn", true),
                ("failed", Some("errored"), "followUp", false),
                ("failed", Some("interrupted"), "steer", true),
            ],
            Behind::RefusedPrompt => &[("failed", Some("busy"), "turn", false)],
            Behind::CancelledPrompt => &[
                ("cancelled", None, "followUp", false),
                ("failed", Some("unknown"), "turn", true),
            ],
            Behind::EndedTurn => &[("running", Some("unconfirmed"), "turn", true)],
            Behind::OpenPrompt => &[
                ("queued", None, "followUp", false),
                ("running", Some("unconfirmed"), "turn", false),
                ("running", Some("unconfirmed"), "followUp", true),
                ("running", Some("not_linked"), "turn", true),
                ("done", None, "turn", true),
            ],
            Behind::ACreate | Behind::AJob => &[],
        }
    }

    fn how(&self) -> Result<How> {
        Ok(match self.behind {
            Behind::ACreate => How::Create {
                key: "create-key".try_into()?,
            },
            Behind::AJob => How::Product {
                kind: "job".try_into()?,
                receipt: "receipt".try_into()?,
            },
            _ => How::Prompt {
                session: "h:session-a".try_into()?,
                request: "request-s".try_into()?,
            },
        })
    }

    fn ono(&self) -> Result<OnoFacts> {
        let mut ono = OnoFacts::default();
        let replies = self.replies();
        let Some((state, code, delivery, has_ended)) =
            replies.get(self.variant % replies.len().max(1))
        else {
            return Ok(ono);
        };
        let reply = |content| Reply {
            asked_at: LATER,
            answered_at: LATER,
            content,
        };
        let mut content = json!({ "submission": {
            "agentId": "h:session-a", "requestId": "request-s", "delivery": delivery, "state": state,
        } });
        if let Some(code) = code {
            content["submission"]["error"] = json!({ "code": code });
        }
        let mut session = recorded("requested_session")?;
        if *has_ended {
            session["agent"]["status"] = json!("unavailable");
        }
        let about = AboutPrompt {
            reply: reply(content),
            session: Some(reply(session)),
            busy: Busy::NeverTyped,
        };
        ono.starts.insert("s".try_into()?, about);
        Ok(ono)
    }

    fn assess(&mut self) -> Result<bool> {
        let others = [Why::Unread, Why::Unreadable, Why::NotFound, Why::Busy];
        let others = others.iter().cycle().skip(self.variant);
        let evidence = self.list.iter().zip(others).map(|(look, other)| {
            let fact = look.fact.fact(other.clone())?;
            Ok(seen(fact, look.span))
        });
        let evidence = evidence.collect::<Result<_>>()?;
        // The record was read in the first millisecond.
        let latest = latest("project-example", "lead", vec![start(self.how()?)?], 0)?;
        let found = assess(&latest, &self.ono()?, &Product::of(evidence));
        let action = &found.starts.first().ok_or("no start")?.action;
        self.found = Maybe::Some(Judged {
            result: ALook {
                fact: WhatItSays::of(&action.fact),
                span: span(action),
            },
            is_clear: !is_held(&found, "s"),
        });
        Ok(true)
    }
}

/// Whether this start holds the task, whatever else does.
fn is_held(found: &Assessment, start: &str) -> bool {
    let is_it = |hold: &Hold| matches!(hold, Hold::Start(id) if id.as_str() == start);
    found.holds.iter().any(is_it)
}

impl World for Clearing {
    fn reset(seed: u64) -> Self {
        let kinds = [
            Behind::TakenPrompt,
            Behind::RefusedPrompt,
            Behind::CancelledPrompt,
            Behind::EndedTurn,
            Behind::OpenPrompt,
            Behind::ACreate,
            Behind::AJob,
        ];
        let seed = seed as usize;
        Self {
            behind: kinds[seed % kinds.len()],
            list: vec![],
            found: Maybe::None,
            variant: seed / kinds.len(),
        }
    }

    fn act(&mut self, action: &str, args: Vec<Value>) -> Result<bool> {
        match action {
            "the_product_adds" => {
                let (fact, asked, answered) = all(args)?;
                self.list.push(ALook {
                    fact,
                    span: Span { asked, answered },
                });
            }
            "assess" => return self.assess(),
            other => return Err(format!("unknown action {other}").into()),
        }
        Ok(true)
    }
}

// ─── A start that was no prompt ──────────────────────────────────────────────

#[derive(Clone, Copy, Debug, Serialize)]
enum Kind {
    Create,
    Product,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
struct Has {
    never: bool,
    proof: bool,
    in_part: bool,
}

impl Has {
    /// All of it was seen after the record was read, also that there is nothing.
    fn evidence(self, is_turned: bool) -> Result<Vec<facts::Observed<ActionFact>>> {
        let mut all = Vec::new();
        for (is_there, fact) in [
            (self.never, ActionFact::NotStarted),
            (self.proof, ActionFact::Started),
            (self.in_part, in_part()?),
        ] {
            if is_there {
                all.push(facts::Observed {
                    fact,
                    asked_at: LATER,
                    answered_at: LATER,
                });
            }
        }
        if all.is_empty() {
            all.push(facts::Observed {
                fact: ActionFact::Unknown(Why::NoEvidence),
                asked_at: LATER,
                answered_at: LATER,
            });
        }
        if is_turned {
            all.reverse();
        }
        Ok(all)
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
enum Prompt {
    CanStillCome,
    Refused,
    Taken,
    Unclear,
}

#[derive(Clone, Copy, Debug, Serialize)]
enum Work {
    NotStarted,
    Started,
    Unknown,
}

#[derive(Clone, Copy, Debug, Serialize)]
struct Found {
    evidence: Has,
    prompt: Prompt,
    work: Work,
    held: bool,
}

fn found(evidence: Has, assessed: &Assessment) -> Result<Found> {
    let state = assessed.starts.first().ok_or("no start")?;
    Ok(Found {
        evidence,
        prompt: match state.prompt.as_ref().map(|prompt| &prompt.fact) {
            Some(PromptFact::Queued) => Prompt::CanStillCome,
            Some(PromptFact::Refused) => Prompt::Refused,
            Some(PromptFact::Taken { .. }) => Prompt::Taken,
            Some(PromptFact::Unknown(_)) | None => Prompt::Unclear,
        },
        work: match state.action.fact {
            ActionFact::NotStarted => Work::NotStarted,
            ActionFact::Started => Work::Started,
            ActionFact::Unknown(_) => Work::Unknown,
        },
        held: !assessed.holds.is_empty(),
    })
}

#[derive(Serialize)]
struct Direct {
    kind: Kind,
    is_open: bool,
    ran: bool,
    shut_out: bool,
    found: Maybe<Found>,
    #[serde(skip)]
    is_turned: bool,
}

impl World for Direct {
    fn reset(seed: u64) -> Self {
        Self {
            kind: if seed.is_multiple_of(2) {
                Kind::Create
            } else {
                Kind::Product
            },
            is_open: true,
            ran: false,
            shut_out: false,
            found: Maybe::None,
            is_turned: !(seed / 2).is_multiple_of(2),
        }
    }

    fn act(&mut self, action: &str, args: Vec<Value>) -> Result<bool> {
        match action {
            "it_begins" => {
                self.is_open = false;
                self.ran = !self.shut_out;
            }
            "product_shuts_it_out" => self.shut_out = true,
            "assess" => {
                let (never, proof, in_part) = all(args)?;
                let has = Has {
                    never,
                    proof,
                    in_part,
                };
                let how = match self.kind {
                    Kind::Create => How::Create {
                        key: "create-key".try_into()?,
                    },
                    Kind::Product => How::Product {
                        kind: "job".try_into()?,
                        receipt: "receipt".try_into()?,
                    },
                };
                let latest = latest("project-example", "lead", vec![start(how)?], 0)?;
                // Somebody has the role, so that only the start can hold the task.
                let mut world = Holder::new();
                world.project = Maybe::Some(AboutTheProject {
                    asked: 1,
                    read: Maybe::Some(Maybe::Some(Session::A)),
                    answered: Maybe::Some(1),
                });
                world.session = Maybe::Some(AboutASession {
                    of: Session::A,
                    asked: 1,
                    lives: Maybe::Some(true),
                    answered: Maybe::Some(1),
                });
                let product = Product::of(has.evidence(self.is_turned)?);
                let assessed = assess(&latest, &world.ono()?, &product);
                self.found = Maybe::Some(found(has, &assessed)?);
            }
            other => return Err(format!("unknown action {other}").into()),
        }
        Ok(true)
    }
}

// ─── With the replies of the real ono ────────────────────────────────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Asking {
    project_id: String,
    role: String,
    session: String,
    request: String,
    project: Option<Value>,
    holder: Option<Value>,
    submission: Option<Value>,
    /// `agents_get` of `session`, if anybody asked.
    #[serde(default)]
    about_session: Option<Value>,
    /// Whether somebody vouches for the host of this start, and for that of another one.
    is_vouched: bool,
    is_another_vouched: bool,
    has: Has,
    is_turned: bool,
}

#[derive(Serialize)]
enum Who {
    /// By its address.
    Is(String),
    Vacant,
    Nobody,
    Unread,
}

#[derive(Serialize)]
struct Answer {
    who: Who,
    found: Found,
    /// By the start itself, and not by a role that nobody has.
    is_start_held: bool,
}

fn answer(asked: Asking) -> Result<Answer> {
    let prompt = |request: &str| -> Result<How> {
        Ok(How::Prompt {
            session: asked.session.as_str().try_into()?,
            request: request.try_into()?,
        })
    };
    let mut other = start(prompt("another-request")?)?;
    other.id = "other".try_into()?;
    let starts = vec![start(prompt(&asked.request)?)?, other.clone()];
    let latest = latest(&asked.project_id, &asked.role, starts, 0)?;
    let reply = |content: Value, at: Time| Reply {
        asked_at: Timestamp(at),
        answered_at: Timestamp(at),
        content,
    };
    let busy = |is_vouched| match is_vouched {
        true => Busy::NeverTyped,
        false => Busy::Unknown,
    };
    let mut ono = OnoFacts {
        project: asked.project.map(|content| reply(content, 1)),
        holder: asked.holder.map(|content| reply(content, 2)),
        starts: BTreeMap::new(),
    };
    if let Some(content) = asked.submission {
        let about = AboutPrompt {
            reply: reply(content, 2),
            // Before the other one or after it.
            session: asked
                .about_session
                .map(|content| reply(content, if asked.is_turned { 1 } else { 3 })),
            busy: busy(asked.is_vouched),
        };
        ono.starts.insert("s".try_into()?, about);
    }
    // The other start is settled, so that it holds nothing.
    let submission = json!({
        "agentId": asked.session, "requestId": "another-request", "delivery": "turn", "state": "completed",
    });
    let about = AboutPrompt {
        reply: reply(json!({ "submission": submission }), 1),
        session: None,
        busy: busy(asked.is_another_vouched),
    };
    ono.starts.insert(other.id, about);

    let product = Product::of(asked.has.evidence(asked.is_turned)?);
    let mut assessed = assess(&latest, &ono, &product);
    // The product says the same of both, so what it has against itself is about both.
    let is_of_the_other = |hold: &Hold| matches!(hold, Hold::Start(id) if id.as_str() == "other");
    assessed.holds.retain(|hold| !is_of_the_other(hold));
    let who = match &assessed.holder.fact {
        facts::Holder::Session(session) => Who::Is(session.to_string()),
        facts::Holder::Vacant => Who::Vacant,
        facts::Holder::Unknown(WhyNoHolder::Gone) => Who::Nobody,
        facts::Holder::Unknown(WhyNoHolder::Unread) => Who::Unread,
        facts::Holder::Unknown(why) => return Err(format!("{why:?}").into()),
    };
    Ok(Answer {
        who,
        found: found(asked.has, &assessed)?,
        is_start_held: is_held(&assessed, "s"),
    })
}

// ─── The driver ──────────────────────────────────────────────────────────────

trait World: Serialize {
    fn reset(seed: u64) -> Self;
    /// Whether that was possible.
    fn act(&mut self, action: &str, args: Vec<Value>) -> Result<bool>;
}

fn all<T: DeserializeOwned>(args: Vec<Value>) -> Result<T> {
    Ok(serde_json::from_value(Value::Array(args))?)
}

fn one<T: DeserializeOwned>(args: Vec<Value>) -> Result<T> {
    Ok(serde_json::from_value(
        args.into_iter().next().ok_or("no argument")?,
    )?)
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    Reset {
        seed: u64,
    },
    Step {
        action: String,
        #[serde(default)]
        args: Vec<Value>,
    },
    Quit,
}

fn drive<W: World>() -> Result<()> {
    let mut world = None;
    for line in io::stdin().lines() {
        let took = match serde_json::from_str(&line?)? {
            Request::Quit => break,
            Request::Reset { seed } => {
                world = Some(W::reset(seed));
                true
            }
            Request::Step { action, args } => {
                let action = action.rsplit("::").next().unwrap_or(&action);
                world.as_mut().ok_or("not begun")?.act(action, args)?
            }
        };
        let outcome = if took { "took" } else { "refused" };
        println!("{}", json!({ "outcome": outcome, "state": world }));
    }
    Ok(())
}

fn main() -> Result<()> {
    match std::env::args().nth(1).unwrap_or_default().as_str() {
        "holder" => drive::<Holder>(),
        "look" => drive::<Look>(),
        "weighing" => drive::<Weighing>(),
        "clearing" => drive::<Clearing>(),
        "direct" => drive::<Direct>(),
        "assess" => {
            for line in io::stdin().lines() {
                let answer = answer(serde_json::from_str(&line?)?)?;
                println!("{}", serde_json::to_string(&answer)?);
            }
            Ok(())
        }
        other => Err(format!("unknown part {other}").into()),
    }
}
