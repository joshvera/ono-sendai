//! `Asking`: one run, one question after the other.
//!
//! The program passes on the lines that it gets from the driver, and writes down what it is asked. A thread asks through onod's
//! own code, and has its result as soon as onod has. The driver tells it only when the model says that onod reads: until then it
//! holds back what the program writes during a question. What it writes between two questions, or before the first, is really there.
use crate::{Done, Driven, Maybe, adapters, arg, digest, is_alive, kept, project, until};
use adapters::Setup;
use ono_handoff::{
    facts::{ActionFact, ContentFact, Observed, OnoFacts, ProductFacts, Why, WorkFact, assess},
    names::{Position, ProjectId, Revision, Scope, Timestamp},
    record::{ContentRef, Contents, How, Record, Start, Task},
    store::{Latest, Tip},
};
use onod::handoff::{
    Ono, Unanswered, Wanted,
    adapter::Asking,
    project::{AboutTask, AboutWork},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    ffi::CString,
    fs::{self, File, OpenOptions},
    io::Write,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

/// The real limit for a question, which only a step that gives up waits for.
const QUESTION_MS: u64 = 2000;
/// A step of the driver has to come sooner than that.
const SLACK: Duration = Duration::from_millis(1500);
const SOON: Duration = Duration::from_secs(20);
const END: u64 = 3;
/// The millisecond in which the record was read.
const BEGAN: u64 = 1_800_000_000_000;

#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
enum Subject {
    AContent,
    AStart,
    TheWork,
}
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
enum Content {
    Matches,
    Differs,
    Missing,
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
enum Piece {
    ItRan,
    ItNeverCan,
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
enum Reading {
    ContentIs(Content),
    Has(Vec<Piece>),
    StillOpen,
    AllOver,
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
enum Said {
    Says(Reading),
    CannotSay,
    Garbled,
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
struct Line {
    id: Maybe<usize>,
    said: Said,
    about: usize,
    seen_at: u64,
    was_asked: bool,
}
#[derive(Clone, PartialEq, Debug, Serialize)]
enum Outcome {
    NotAnswered,
    CalledUnknown,
    IsUnread(Reading),
    Found(Reading),
}
#[derive(Clone, Debug, Serialize)]
struct Span {
    asked: u64,
    answered: u64,
}
#[derive(Clone, Debug, Serialize)]
struct Finding {
    outcome: Outcome,
    span: Span,
    comes_from: Maybe<Line>,
    is_late: bool,
}

fn fits(reading: &Reading, subject: Subject) -> bool {
    match reading {
        Reading::ContentIs(_) => subject == Subject::AContent,
        Reading::Has(_) => subject == Subject::AStart,
        Reading::StillOpen | Reading::AllOver => subject == Subject::TheWork,
    }
}

// ─── The clock ───────────────────────────────────────────────────────────────

/// ono's, which only the driver moves. Whoever has seen that it is still the millisecond of the record sleeps until the next one.
#[derive(Clone, Default)]
struct Clock(Arc<(Mutex<Time>, Condvar)>);
#[derive(Default)]
struct Time {
    now: u64,
    was_seen: bool,
    somebody_sleeps: bool,
}
impl Clock {
    fn at(&self) -> u64 {
        self.0.0.lock().unwrap_or_else(PoisonError::into_inner).now
    }
    fn somebody_sleeps(&self) -> bool {
        let time = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        time.somebody_sleeps
    }
    fn goes_on(&self) {
        let (time, moved) = &*self.0;
        time.lock().unwrap_or_else(PoisonError::into_inner).now += 1;
        moved.notify_all();
    }
}
impl Ono for Clock {
    fn now(&mut self) -> Timestamp {
        let (time, moved) = &*self.0;
        let mut time = time.lock().unwrap_or_else(PoisonError::into_inner);
        while time.now == 0 && time.was_seen {
            time.somebody_sleeps = true;
            time = moved.wait(time).unwrap_or_else(PoisonError::into_inner);
        }
        time.was_seen = true;
        Timestamp(BEGAN + time.now)
    }
    fn look_up(&mut self, _: Vec<Wanted>) -> Result<Vec<Value>, Unanswered> {
        Err(Unanswered::Because("the driver has no worker".into()))
    }
}

// ─── The project ─────────────────────────────────────────────────────────────

/// The program, by the files between it and the driver.
struct Program {
    /// It writes what comes here.
    says: File,
    heard: PathBuf,
    pid: PathBuf,
}
impl Program {
    /// Sets it as the adapter of this project.
    fn set(setup: &Setup, project: &ProjectId) -> Done<Self> {
        let [says, heard, pid] = ["says", "heard", "pid"].map(|name| setup.root.join(name));
        let name = CString::new(says.as_os_str().as_bytes())?;
        // SAFETY: the name is a string that ends.
        if unsafe { libc::mkfifo(name.as_ptr(), 0o600) } != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        // What it reads goes to a child, which has the error output as well.
        let script = format!(
            r#"echo $$ > '{}'
exec 3<&0
cat <&3 >> '{}' &
echo 'an adapter can write here' >&2
while IFS= read -r line; do
if [ "$line" = end ]; then exit; fi
printf '%s\n' "$line"
done <> '{}'"#,
            pid.display(),
            heard.display(),
            says.display()
        );
        setup.set(project, &script);
        let says = OpenOptions::new().read(true).write(true).open(says)?;
        Ok(Self { says, heard, pid })
    }
    fn writes(&mut self, line: &str) -> Done<()> {
        Ok(self.says.write_all(format!("{line}\n").as_bytes())?)
    }
    /// The IDs of the questions that it has, in their order.
    fn ids(&self) -> Vec<String> {
        let text = fs::read_to_string(&self.heard).unwrap_or_default();
        text.split_inclusive('\n')
            .filter(|line| line.ends_with('\n'))
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter_map(|question| Some(question["id"].as_str()?.to_owned()))
            .collect()
    }
}

/// What it would write if it could guess the ID.
const GUESS: &str = "guess";

fn answer(said: &Said, garbled: u64) -> Value {
    match said {
        Said::CannotSay => json!("unknown"),
        Said::Says(Reading::ContentIs(Content::Matches)) => json!("matches"),
        Said::Says(Reading::ContentIs(Content::Differs)) => json!("differs"),
        Said::Says(Reading::ContentIs(Content::Missing)) => json!("missing"),
        Said::Says(Reading::StillOpen) => json!("open"),
        Said::Says(Reading::AllOver) => json!("over"),
        Said::Says(Reading::Has(pieces)) => pieces
            .iter()
            .map(|piece| match piece {
                Piece::ItRan => json!("started"),
                Piece::ItNeverCan => json!("not_started"),
            })
            .collect(),
        // A word that is not in any list, a list with one, and the form of another project.
        Said::Garbled => match garbled % 3 {
            0 => json!("perhaps"),
            1 => json!(["started", "perhaps"]),
            _ => json!({"answer": "matches"}),
        },
    }
}

// ─── onod ────────────────────────────────────────────────────────────────────

fn latest(project: &ProjectId, subjects: &[Subject]) -> Done<Latest> {
    let content = |name: String| -> Done<ContentRef> {
        Ok(ContentRef {
            locator: name.try_into()?,
            sha256: digest(),
        })
    };
    let mut contents = Contents {
        owner: "orchestrator".to_owned().try_into()?,
        decision: content("decision".into())?,
        acceptance: content("acceptance".into())?,
        evidence: vec![],
        starts: vec![],
    };
    for (n, subject) in subjects.iter().enumerate() {
        match subject {
            Subject::AContent => contents.evidence.push(content(format!("text-{n}"))?),
            Subject::AStart => contents.starts.push(Start {
                late: None,
                id: format!("start-{n}").try_into()?,
                against: Revision::FIRST,
                how: How::Prompt {
                    session: "mac:session".try_into()?,
                    request: format!("prompt-{n}").try_into()?,
                },
            }),
            Subject::TheWork => {}
        }
    }
    let task = Task {
        project: project.clone(),
        scope: Scope::try_from("task")?,
    };
    Ok(Latest {
        record: Record::new(task, Revision::FIRST, None, contents)?,
        tip: Tip {
            revision: Revision::FIRST,
            record: digest(),
            position: Position::try_from("position")?,
        },
        read_at: Timestamp(BEGAN),
    })
}

struct Told {
    outcome: Outcome,
    span: Span,
    has_failed: bool,
}

fn span<T>(seen: &Observed<T>) -> Span {
    Span {
        asked: seen.asked_at.0 - BEGAN,
        answered: seen.answered_at.0 - BEGAN,
    }
}

/// Asks about the n-th subject as `status` and `pending` do, and says what the crate makes of the answer.
fn ask(
    latest: &Latest,
    (n, subject): (usize, Subject),
    adapter: &mut Asking,
    clock: &mut Clock,
) -> Done<Told> {
    let task = latest.record.task();
    let mut about = AboutTask::new(latest.read_at);
    let weighed = |about: &AboutTask| assess(latest, &OnoFacts::default(), about);
    let told = match subject {
        Subject::AContent => {
            let all = &latest.record.contents().evidence;
            let name = format!("text-{n}");
            let at = all.iter().position(|of| of.locator.as_str() == name);
            let at = at.ok_or("no such text")?;
            about.ask_content(task, &all[at], adapter, clock);
            // After the decision and the acceptance.
            let seen = weighed(&about).contents.swap_remove(at + 2);
            let has_failed = about.failure_of_content(&all[at]).is_some();
            let is = |content| Outcome::Found(Reading::ContentIs(content));
            let outcome = match seen.fact {
                ContentFact::Matches => is(Content::Matches),
                ContentFact::Differs => is(Content::Differs),
                ContentFact::Missing => is(Content::Missing),
                ContentFact::Unknown if has_failed => Outcome::NotAnswered,
                ContentFact::Unknown => Outcome::CalledUnknown,
            };
            Told {
                outcome,
                span: span(&seen),
                has_failed,
            }
        }
        Subject::AStart => {
            let all = &latest.record.contents().starts;
            let name = format!("start-{n}");
            let at = all.iter().position(|of| of.id.as_str() == name);
            let at = at.ok_or("no such start")?;
            about.ask_start(task, &all[at], adapter, clock);
            let seen = weighed(&about).starts.swap_remove(at).action;
            let has = |pieces: &[Piece]| Outcome::Found(Reading::Has(pieces.into()));
            let outcome = match &seen.fact {
                ActionFact::Started => has(&[Piece::ItRan]),
                ActionFact::NotStarted => has(&[Piece::ItNeverCan]),
                ActionFact::Unknown(Why::Contradictory) => has(&[Piece::ItRan, Piece::ItNeverCan]),
                ActionFact::Unknown(Why::NoEvidence) => has(&[]),
                ActionFact::Unknown(Why::NotAnswered) => Outcome::NotAnswered,
                ActionFact::Unknown(Why::Unread) => Outcome::IsUnread(Reading::Has(vec![])),
                ActionFact::Unknown(why) => return Err(format!("{why:?}").into()),
            };
            // The crate gives a contradiction the time of the record, since it holds the start in any case. So this has the times
            // that onod noted for the evidence.
            let evidence = about.start(task, &all[at]);
            let noted = match (&seen.fact, evidence.first()) {
                (ActionFact::Unknown(Why::Contradictory), Some(first)) => span(first),
                _ => span(&seen),
            };
            Told {
                outcome,
                span: noted,
                has_failed: about.failure_of_start(&all[at].id).is_some(),
            }
        }
        Subject::TheWork => {
            let work = AboutWork::new(latest.read_at, adapter, clock);
            let seen = work.work(&latest.record);
            let has_failed = !work.unanswered().is_empty();
            // As the list takes it: what was not asked for later does not count.
            let is = |reading| match seen.asked_at > latest.read_at {
                true => Outcome::Found(reading),
                false => Outcome::IsUnread(reading),
            };
            let outcome = match seen.fact {
                WorkFact::Open => is(Reading::StillOpen),
                WorkFact::Over => is(Reading::AllOver),
                WorkFact::Unknown if has_failed => Outcome::NotAnswered,
                WorkFact::Unknown => Outcome::CalledUnknown,
            };
            Told {
                outcome,
                span: span(&seen),
                has_failed,
            }
        }
    };
    Ok(told)
}

/// One call, which asks in a thread of its own.
struct Call {
    asks: Sender<usize>,
    told: Receiver<Result<Told, String>>,
    /// If it is there before the driver may tell it.
    early: Option<Told>,
}
impl Call {
    fn new(setup: &'static Setup, clock: &Clock, subjects: &[Subject]) -> Done<Self> {
        let id: &'static ProjectId = kept(project("p")?);
        let (latest, subjects) = (latest(id, subjects)?, subjects.to_vec());
        let mut clock = clock.clone();
        let (asks, asked) = channel::<usize>();
        let (tells, told) = channel();
        thread::spawn(move || {
            let mut adapter = setup.asking(id);
            for n in asked {
                let told = ask(&latest, (n, subjects[n]), &mut adapter, &mut clock);
                if tells.send(told.map_err(|e| e.to_string())).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            asks,
            told,
            early: None,
        })
    }
    fn has_told(&mut self) -> Done<bool> {
        if self.early.is_none()
            && let Ok(told) = self.told.try_recv()
        {
            self.early = Some(told?);
        }
        Ok(self.early.is_some())
    }
    fn tells(&mut self) -> Done<Told> {
        match self.early.take() {
            Some(told) => Ok(told),
            None => Ok(self.told.recv_timeout(SOON)??),
        }
    }
}

// ─── The model ───────────────────────────────────────────────────────────────

pub struct Machine {
    root: PathBuf,
    subjects: Vec<Subject>,
    program: Option<Program>,
    call: Call,
    clock: Clock,
    end: u64,
    /// How many lines the program may write.
    lines: usize,
    /// How the lines look that cannot be read.
    garbled: u64,
    at: usize,
    /// By ono's clock and by the real one.
    asked: Option<(u64, Instant)>,
    /// The first question that found the program there.
    has_run: bool,
    /// What the program has written and the model has not read, and how much of that it has really written.
    pipe: VecDeque<(Line, String)>,
    out: usize,
    written: usize,
    is_gone: bool,
    has_really_gone: bool,
    is_ended: bool,
    has_failed: bool,
    found: Vec<Option<Finding>>,
}

fn setup(root: &Path) -> &'static Setup {
    kept(Setup::new(root).with_limits(QUESTION_MS, 600_000))
}

impl Machine {
    /// The seed says what each question is about, and whether there is a program.
    pub fn new(root: PathBuf, questions: usize, lines: usize, seed: u64) -> Done<Self> {
        let kinds = [Subject::AContent, Subject::AStart, Subject::TheWork];
        let mut rest = usize::try_from(seed)?;
        let mut subjects = vec![];
        for _ in 0..questions {
            subjects.push(kinds[rest % 3]);
            rest /= 3;
        }
        let setup = setup(&root);
        let program = match seed % 8 {
            7 => None,
            _ => Some(Program::set(setup, &project("p")?)?),
        };
        let clock = Clock::default();
        Ok(Self {
            call: Call::new(setup, &clock, &subjects)?,
            root,
            found: vec![None; questions],
            subjects,
            program,
            clock,
            end: if questions == 2 { END } else { 2 },
            lines,
            garbled: seed,
            at: 0,
            asked: None,
            has_run: false,
            pipe: VecDeque::new(),
            out: 0,
            written: 0,
            is_gone: false,
            has_really_gone: false,
            is_ended: false,
            has_failed: false,
        })
    }

    fn is_done(&self) -> bool {
        self.is_ended || self.at == self.subjects.len()
    }
    fn was_put(&self, n: usize) -> bool {
        n < self.at || n == self.at && self.asked.is_some()
    }
    fn program(&mut self) -> Done<&mut Program> {
        Ok(self.program.as_mut().ok_or("there is no program")?)
    }

    fn writes(&mut self, line: Line) -> Done<bool> {
        let can = self.program.is_some() && !self.is_gone && !self.is_ended;
        if !can || self.written == self.lines {
            return Ok(false);
        }
        let id = match line.id {
            Maybe::Some(n) => match self.program()?.ids().get(n) {
                Some(id) => id.clone(),
                // The run was over before the program heard it, by a line that was there before. So nobody reads this one.
                None if self.call.has_told()? => GUESS.into(),
                None => return Err("it has not heard this question".into()),
            },
            Maybe::None => GUESS.into(),
        };
        let answer = answer(&line.said, self.garbled);
        let text = json!({"id": id, "answer": answer}).to_string();
        self.pipe.push_back((line, text));
        self.written += 1;
        self.hands_over(false)
    }

    /// The program really writes what it has, unless onod would read it at once.
    fn hands_over(&mut self, is_read: bool) -> Done<bool> {
        if self.asked.is_some() && !is_read {
            return Ok(true);
        }
        if let Some((_, since)) = self.asked
            && since.elapsed() > SLACK
        {
            return Err("this machine is too slow for the limit of a question".into());
        }
        let more: Vec<String> = self
            .pipe
            .iter()
            .skip(self.out)
            .map(|l| l.1.clone())
            .collect();
        self.out = self.pipe.len();
        let goes = self.is_gone && !self.has_really_gone;
        self.has_really_gone |= goes;
        for line in more {
            self.program()?.writes(&line)?;
        }
        if goes {
            self.program()?.writes("end")?;
        }
        Ok(true)
    }

    /// Whether a question of another call reaches a program of its own while it is still the millisecond of the record.
    fn asks_at_once(&self) -> Done<bool> {
        let root = self.root.join("early");
        fs::create_dir_all(&root)?;
        let setup = setup(&root);
        let mut program = Program::set(setup, &project("p")?)?;
        let clock = Clock::default();
        let call = Call::new(setup, &clock, &self.subjects)?;
        call.asks.send(0)?;
        // It does one or the other.
        let is_put = || program.pid.exists();
        if !until(SOON, || clock.somebody_sleeps() || is_put()) {
            return Err("it neither asks nor waits".into());
        }
        let is_early = is_put();
        program.writes("end")?;
        clock.goes_on();
        // What it makes of a program that says nothing is for the steps of the model to show.
        call.told.recv_timeout(SOON)??;
        fs::remove_dir_all(&root)?;
        Ok(is_early)
    }

    fn onod_asks(&mut self) -> Done<bool> {
        if self.program.is_none() || self.is_done() || self.asked.is_some() {
            return Ok(false);
        }
        let now = self.clock.at();
        if now == 0 {
            // `asks_at_once` looks whether it does.
            return Ok(false);
        }
        let count = self.at + 1;
        self.call.asks.send(self.at)?;
        let (call, program) = (&mut self.call, self.program.as_ref());
        // It can be over before the program has heard anything, by what was there before.
        let mut trouble = None;
        let is_put = until(SOON, || {
            let told = call.has_told();
            let has_told = matches!(told, Ok(true));
            trouble = told.err();
            has_told || trouble.is_some() || program.is_some_and(|p| p.ids().len() >= count)
        });
        if let Some(trouble) = trouble {
            return Err(trouble);
        }
        if !is_put {
            return Err("the question did not come".into());
        }
        self.has_run = true;
        self.asked = Some((now, Instant::now()));
        Ok(true)
    }

    /// The question is settled, and the model has read this line for it, or none.
    fn settles(&mut self, line: Option<Line>) -> Done<()> {
        let told = self.call.tells()?;
        let has_failed = told.has_failed;
        self.add(told, line.filter(|_| !has_failed));
        self.asked = None;
        if has_failed {
            self.has_failed = true;
            // The run is over if its program is.
            self.is_ended = match &self.program {
                Some(program) => !self.has_run || !is_alive(&program.pid),
                None => true,
            };
            let first = self.at;
            for n in first..self.subjects.len() {
                self.call.asks.send(n)?;
                let told = self.call.tells()?;
                self.add_at(n, told, None);
            }
        }
        Ok(())
    }
    fn add(&mut self, told: Told, line: Option<Line>) {
        self.add_at(self.at, told, line);
        self.at += 1;
    }
    fn add_at(&mut self, n: usize, told: Told, line: Option<Line>) {
        let of = match &line {
            Some(Line {
                id: Maybe::Some(of),
                ..
            }) => self.found[*of].as_ref(),
            _ => None,
        };
        let is_late = of.is_some_and(|f| {
            f.outcome == Outcome::NotAnswered && matches!(f.comes_from, Maybe::None)
        });
        self.found[n] = Some(Finding {
            outcome: told.outcome,
            span: told.span,
            comes_from: line.into(),
            is_late,
        });
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        if let Some(program) = &mut self.program {
            let _ = program.writes("end");
        }
        self.clock.goes_on();
        // The thread ends with the last question, and its program before it.
        self.call.asks = channel().0;
        while self.call.told.recv_timeout(SOON).is_ok() {}
    }
}

impl Driven for Machine {
    fn step(&mut self, action: &str, args: &[Value]) -> Done<bool> {
        let now = self.clock.at();
        match action {
            "time_goes_on" => {
                if now == self.end || self.is_done() {
                    return Ok(false);
                }
                // If it does, the state shows a question that the model does not know.
                if now == 0 && self.program.is_some() && self.asks_at_once()? {
                    self.asked = Some((0, Instant::now()));
                }
                self.clock.goes_on();
                Ok(true)
            }
            // It answers what it was asked, or writes the next answer before the question.
            "writes" => {
                let line: Line = arg(args, 0)?;
                let is_possible = match &line.said {
                    Said::Says(reading) => fits(reading, self.subjects[line.about]),
                    Said::CannotSay | Said::Garbled => line.was_asked,
                };
                let id = match line.was_asked {
                    true => Maybe::Some(line.about),
                    false => Maybe::None,
                };
                let is_now = line.seen_at == now && line.id == id;
                if !is_possible || !is_now || line.was_asked != self.was_put(line.about) {
                    return Ok(false);
                }
                self.writes(line)
            }
            "the_program_ends" => {
                if self.program.is_none() || self.is_gone || self.is_done() {
                    return Ok(false);
                }
                self.is_gone = true;
                self.hands_over(false)
            }
            "onod_asks" => self.onod_asks(),
            "onod_finds_no_program" => {
                if self.program.is_some() || self.is_done() || now == 0 {
                    return Ok(false);
                }
                self.call.asks.send(self.at)?;
                self.settles(None)?;
                Ok(true)
            }
            "onod_reads_a_line" => {
                if self.asked.is_none() || self.pipe.is_empty() || self.is_done() {
                    return Ok(false);
                }
                self.hands_over(true)?;
                let line = self.pipe.pop_front().map(|(line, _)| line);
                self.out -= 1;
                self.settles(line)?;
                Ok(true)
            }
            "onod_gives_up" => {
                if self.asked.is_none() || self.is_done() {
                    return Ok(false);
                }
                self.settles(None)?;
                Ok(true)
            }
            "onod_sees_the_end" => {
                let is_there = self.is_gone && self.pipe.is_empty();
                if self.asked.is_none() || !is_there || self.is_done() {
                    return Ok(false);
                }
                self.hands_over(true)?;
                self.settles(None)?;
                Ok(true)
            }
            // What it says from memory is its own duty, and onod cannot tell.
            _ => Ok(false),
        }
    }

    fn told(&mut self) -> Done<Value> {
        let subjects: BTreeMap<_, _> = self.subjects.iter().enumerate().collect();
        let found: BTreeMap<_, _> = self
            .found
            .iter()
            .cloned()
            .map(Maybe::from)
            .enumerate()
            .collect();
        let pipe: Vec<_> = self.pipe.iter().map(|(line, _)| line).collect();
        Ok(json!({
            "clock": self.clock.at(),
            "subjects": subjects,
            "has_program": self.program.is_some(),
            "at": self.at,
            "asked": Maybe::from(self.asked.map(|(at, _)| at)),
            "pipe": pipe,
            "written": self.written,
            "is_gone": self.is_gone,
            "is_ended": self.is_ended,
            "found": found,
            "has_failed": self.has_failed,
        }))
    }
}
