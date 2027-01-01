//! The adapter for `specs/handoff-reads.spock`: what an agent is told by `status` and `pending`.
//!
//! Real are the configuration, the repository with its records, the log with the session, the
//! processes that call, and all that `onod::handoff` does with them. The driver plays ono. No project
//! has an adapter here: `examples/handoff_adapter.rs` has what comes of one. How
//! onod asks the worker is in `tests/handoff.rs`, and how the worker answers in
//! `specs/handoff-lookups.spock` and `packages/ono-worker/test/lookup.test.mjs`.
#[path = "../tests/common/adapters.rs"]
mod adapters;
#[path = "../tests/common/mod.rs"]
mod common;
#[path = "../tests/common/family.rs"]
mod family;
#[path = "../tests/common/records.rs"]
mod records;
use adapters::Setup;
use common::*;
use family::{Family, Terminal, kin, run_as_kin};
use ono_handoff::{
    git::GitStore,
    names::{Digest, ProjectId, Revision, Scope, Timestamp},
    record::{ContentRef, Task},
    store::{Listed, PublishError, Receipt, Request, Store, Trouble, Wake, Whole},
};
use ono_harnesses::event::{Assignment, Harness, Role};
use onod::{
    caller::{Caller as Chain, Roots},
    config::Config,
    handoff::{self, HeldBy, Known, KnownOf, Ono, Standing, Unanswered, Untold, Wanted},
    process::ProcessIdentity,
};
use records::{OTHER, PROJECT, Repository, SCOPE, offer, text};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    io::{self, BufRead},
};

type Failure = Box<dyn std::error::Error>;
type Done<T> = Result<T, Failure>;

/// An `Option` as Spock writes it.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
enum Maybe<T> {
    None,
    Some(T),
}
impl<T> From<Option<T>> for Maybe<T> {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::None, Self::Some)
    }
}

/// A task that only a wake speaks of.
const WOKEN: &str = "woken";

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
enum Offer {
    V1,
    V2,
}
#[derive(Clone, Copy, PartialEq, Deserialize)]
enum Names {
    Nothing,
    One(Offer),
    Both,
    Misnamed,
}
#[derive(Clone, Copy, PartialEq, Deserialize)]
enum Damage {
    Sound,
    WentBack,
    Broken,
    Dumb,
}
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
enum Project {
    Mine,
    Other,
}
impl Project {
    fn id(self) -> ProjectId {
        let id = match self {
            Self::Mine => PROJECT,
            Self::Other => OTHER,
        };
        ProjectId::try_from(id).expect("an ID")
    }
    fn of(id: &ProjectId) -> Done<Self> {
        let all = [Self::Mine, Self::Other];
        let found = all.into_iter().find(|project| project.id() == *id);
        Ok(found.ok_or("a project that is nobody's")?)
    }
}
#[derive(Clone, Copy, PartialEq, Deserialize)]
enum Caller {
    Agent,
    Below,
    Stranger,
}
#[derive(Clone, Copy, PartialEq, Deserialize)]
enum Link {
    Connected,
    Offline,
    TooOld,
}
#[derive(Clone, Copy, PartialEq, Deserialize)]
enum Meanwhile {
    Quiet,
    Delivers,
    Breaks,
    Moves,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
enum Behind {
    Unknown,
    For(Offer),
}
#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
enum Prompt {
    NotAsked,
    Waits,
    Taken,
}
#[derive(Clone, Debug, Serialize)]
struct Shown {
    of: Project,
    revision: u32,
    held: bool,
    first: Maybe<Behind>,
    second: Maybe<Behind>,
    prompt: Maybe<Prompt>,
    vouched: bool,
}
#[derive(Clone, Copy, Debug, Serialize)]
enum State {
    Unsure(u32),
    Held,
}
#[derive(Clone, Debug, Serialize)]
struct Tasks {
    of: Project,
    task: Maybe<State>,
    woken: Maybe<State>,
    foreign: bool,
}
#[derive(Clone, Debug, Serialize)]
enum Answer {
    Silence,
    Refused,
    #[serde(rename = "NoAnswer")]
    Failed,
    NoRecord(Project),
    Status(Shown),
    List(Tasks),
}
impl Answer {
    fn without(untold: &Untold) -> Self {
        match untold {
            Untold::Refused(_) => Self::Refused,
            Untold::NoStore(_) | Untold::Config(_) | Untold::Store(_) => Self::Failed,
        }
    }

    fn status(found: Result<handoff::Status, Untold>) -> Done<Self> {
        let status = match found {
            Ok(status) => status,
            Err(untold) => return Ok(Self::without(&untold)),
        };
        if status.verified || status.task.as_str() != SCOPE {
            return Err(format!("another task, or a verified one: {status:?}").into());
        }
        let of = Project::of(&status.project)?;
        let held = status.state == Standing::Held;
        let Some(record) = status.record else {
            return match (status.state, status.trouble) {
                (Standing::NoRecord, None) => Ok(Self::NoRecord(of)),
                (Standing::Held, Some(_)) => Ok(Self::Status(Shown {
                    of,
                    revision: 0,
                    held,
                    first: Maybe::None,
                    second: Maybe::None,
                    prompt: Maybe::None,
                    vouched: false,
                })),
                other => Err(format!("no record, and {other:?}").into()),
            };
        };
        let mut behind = BTreeMap::new();
        let mut prompts = vec![];
        for start in &record.starts {
            behind.insert(start.against.get(), Self::behind(&start.offer)?);
            prompts.push(Self::prompt(start.prompt.as_ref().ok_or("no prompt")?)?);
        }
        let prompt = prompts.first().copied();
        if prompts.iter().any(|other| Some(*other) != prompt) {
            return Err(format!("one was asked for and not the other: {prompts:?}").into());
        }
        let is_known = |state| state != handoff::TextState::Unknown;
        let is_told = |start: &handoff::Started| {
            let held = HeldBy::Start {
                id: start.id.clone(),
            };
            start.work.state != handoff::WorkState::Unknown || !record.holds.contains(&held)
        };
        Ok(Self::Status(Shown {
            of,
            revision: record.revision.get(),
            held,
            first: behind.get(&1).copied().into(),
            second: behind.get(&2).copied().into(),
            prompt: prompt.into(),
            vouched: record.texts.iter().any(|text| is_known(text.state))
                || record.starts.iter().any(is_told),
        }))
    }
    fn behind(found: &handoff::Offer) -> Done<Behind> {
        let digest = match found {
            handoff::Offer::Unknown { .. } => return Ok(Behind::Unknown),
            handoff::Offer::Named { digest, .. } => digest,
        };
        let mut all = [(1, Offer::V1), (2, Offer::V2)].into_iter();
        let named = all.find(|(number, _)| offer(*number) == *digest);
        Ok(Behind::For(named.ok_or("an offer that nobody made")?.1))
    }
    fn prompt(found: &handoff::Prompted) -> Done<Prompt> {
        Ok(match (found.state, found.seen) {
            // Also if it does not say when ono was asked: that is for the model to refuse.
            (handoff::PromptState::Queued, _) => Prompt::Waits,
            (handoff::PromptState::Taken, _) => Prompt::Taken,
            (handoff::PromptState::Unknown, None) => Prompt::NotAsked,
            _ => return Err(format!("nobody said {found:?}").into()),
        })
    }

    fn list(found: Result<handoff::Pending, Untold>) -> Done<Self> {
        let pending = match found {
            Ok(pending) => pending,
            Err(untold) => return Ok(Self::without(&untold)),
        };
        if pending.verified || !pending.unnamed.is_empty() {
            return Err(format!("a verified list, or a strange ref: {pending:?}").into());
        }
        let mut tasks = Tasks {
            of: Project::of(&pending.project)?,
            task: Maybe::None,
            woken: Maybe::None,
            foreign: false,
        };
        for listed in &pending.tasks {
            let state = match (listed.state, listed.revision) {
                (handoff::ListedState::Unknown, Some(revision)) => State::Unsure(revision.get()),
                (handoff::ListedState::Held, None) => State::Held,
                _ => return Err(format!("nobody said {listed:?}").into()),
            };
            match listed.task.as_str() {
                // Both projects have one of this name.
                SCOPE if matches!(tasks.task, Maybe::None) => tasks.task = Maybe::Some(state),
                WOKEN => tasks.woken = Maybe::Some(state),
                _ => tasks.foreign = true,
            }
        }
        Ok(Self::List(tasks))
    }
}

/// Where the session is by ono, and what else a call can meet.
struct World {
    project: Option<Project>,
    link: Link,
    delivered: bool,
    /// Happens once, after the record was read.
    meanwhile: Meanwhile,
    clock: u64,
}
impl World {
    fn happens(&mut self) {
        match std::mem::replace(&mut self.meanwhile, Meanwhile::Quiet) {
            Meanwhile::Quiet => {}
            Meanwhile::Delivers => self.delivered = true,
            Meanwhile::Breaks => self.link = Link::Offline,
            Meanwhile::Moves => self.project = Some(self.elsewhere()),
        }
    }
    fn elsewhere(&self) -> Project {
        match self.project {
            Some(Project::Mine) => Project::Other,
            _ => Project::Mine,
        }
    }
}

struct Watched<'a>(&'a GitStore, &'a RefCell<World>);
impl Store for Watched<'_> {
    fn publish(&self, request: &Request) -> Result<Receipt, PublishError> {
        self.0.publish(request)
    }
    fn read_through(&self, task: &Task, wakes: &[Wake], now: Timestamp) -> Result<Whole, Trouble> {
        let whole = self.0.read_through(task, wakes, now);
        self.1.borrow_mut().happens();
        whole
    }
    fn read(
        &self,
        task: &Task,
        wakes: &[Wake],
        now: Timestamp,
    ) -> Result<ono_handoff::store::Latest, Trouble> {
        self.0.read(task, wakes, now)
    }
    fn tasks(&self) -> Result<Vec<Listed>, Trouble> {
        self.0.tasks()
    }
}

/// ono, as onod reaches it for an agent that it takes to be in this project.
struct Asked<'a>(&'a RefCell<World>, ProjectId);
impl Ono for Asked<'_> {
    fn now(&mut self) -> Timestamp {
        let mut world = self.0.borrow_mut();
        world.clock += 1;
        Timestamp(world.clock)
    }
    fn look_up(&mut self, wanted: Vec<Wanted>) -> Result<Vec<Value>, Unanswered> {
        let world = self.0.borrow();
        match world.link {
            Link::Connected => {}
            Link::Offline => return Err(Unanswered::Because("no connection".into())),
            Link::TooOld => return Err(Unanswered::Because("too old".into())),
        }
        if world.project.map(Project::id).as_ref() != Some(&self.1) {
            return Err(Unanswered::Moved);
        }
        let state = if world.delivered { "running" } else { "queued" };
        let answer = |wanted| match wanted {
            Wanted::ProjectsGet => json!({"revision": 1, "project": {
                "id": self.1, "orchestrator": {"id": "mac:boss", "host": "mac"},
                "roleBindings": {}, "workerRoles": {},
            }}),
            Wanted::AgentsGet { agent_id } => json!({"agent": {"id": agent_id, "status": "idle"}}),
            Wanted::AgentsSubmission {
                agent_id,
                submission_id,
            } => json!({"submission": {
                "agentId": agent_id, "requestId": submission_id, "delivery": "queue", "state": state,
            }}),
        };
        Ok(wanted.into_iter().map(answer).collect())
    }
}

struct Driver {
    family: Family,
    roots: Roots,
    dir: Directory,
    /// No person has set an adapter in it.
    setup: Setup,
    repository: Repository,
    host: Host,
    receipts: Vec<Receipt>,
    damage: Damage,
    is_named: bool,
    lives: bool,
    told: Option<Project>,
    revision: u32,
    world: RefCell<World>,
    answer: Answer,
}

impl Driver {
    fn new() -> Done<Self> {
        let dir = Directory::create();
        let below = |name, program, children| kin(name, program, Terminal::Inherited, children);
        let shell = vec![below("the script's server", "ono", vec![])];
        let agent = vec![
            below("the agent's server", "ono", vec![]),
            below("the shell", "sh", shell),
        ];
        let people = vec![
            kin("agent", "claude", Terminal::None, agent),
            kin("the stranger's server", "ono", Terminal::None, vec![]),
        ];
        let family = Family::start(&dir.0, people, &["kin"]);
        let agent = ProcessIdentity::of(family.pid("agent")).ok_or("the agent is gone")?;
        let mut own = Self {
            roots: Roots::from([("s".into(), agent)]),
            family,
            repository: Repository::new(&dir.0.join("first.git")),
            setup: Setup::new(&dir.0),
            dir,
            host: Host::new(Harness::Claude),
            receipts: vec![],
            damage: Damage::Sound,
            is_named: true,
            lives: true,
            told: None,
            revision: 0,
            world: RefCell::new(Self::world()),
            answer: Answer::Silence,
        };
        own.reset()?;
        Ok(own)
    }
    fn world() -> World {
        World {
            project: Some(Project::Mine),
            link: Link::Connected,
            delivered: false,
            meanwhile: Meanwhile::Quiet,
            clock: 1_000,
        }
    }
    fn reset(&mut self) -> Done<()> {
        // The last one goes with its files.
        self.repository = Repository::new(&self.dir.0.join("records.git"));
        self.repository
            .publish(&Project::Other.id(), 1, vec![], None)?;
        self.receipts.clear();
        self.damage = Damage::Sound;
        self.world = RefCell::new(Self::world());
        self.names_the_store(true)?;
        self.opens()?;
        self.answer = Answer::Silence;
        Ok(())
    }

    /// `init_started` and `init_lost` of the spec, for the models that begin there.
    fn begins(&mut self, model: &str) -> Done<()> {
        if !["a_prompt_is_out", "a_revision_is_lost"].contains(&model) {
            return Ok(());
        }
        self.publishes(Names::One(Offer::V1), true)?;
        if model == "a_revision_is_lost" {
            self.publishes(Names::Nothing, true)?;
            self.damages(Damage::WentBack)?;
        }
        Ok(())
    }

    fn opens(&mut self) -> Done<()> {
        self.host = Host::new(Harness::Claude);
        self.lives = true;
        self.world.get_mut().project = Some(Project::Mine);
        self.is_told()
    }
    /// The worker says where the session is.
    fn is_told(&mut self) -> Done<()> {
        self.told = self.world.get_mut().project;
        self.revision += 1;
        let assignment = Assignment {
            role: Role::Worker,
            project_id: self.told.map(|project| project.id().to_string()),
            project_name: None,
            instructions: String::new(),
            revision: self.revision,
        };
        Ok(self.host.log.assign("s", assignment)?)
    }
    fn names_the_store(&mut self, is_named: bool) -> Done<()> {
        self.is_named = is_named;
        let store = |project: Project| (project.id(), self.repository.path().to_owned());
        let both = [store(Project::Mine), store(Project::Other)];
        let handoffs = both.into_iter().filter(|_| is_named).collect();
        let (mut config, revision) = Config::edit(&self.dir.0)?;
        config.handoffs = handoffs;
        Ok(revision.save(&config)?)
    }

    fn publishes(&mut self, names: Names, brings: bool) -> Done<()> {
        let named = |number| text(&format!("ono-offer:{}", offer(number)), offer(number));
        let number = |offer| if offer == Offer::V1 { 1 } else { 2 };
        let offers: Vec<ContentRef> = match names {
            Names::Nothing => vec![],
            Names::One(offer) => vec![named(number(offer))],
            Names::Both => vec![named(1), named(2)],
            Names::Misnamed => vec![text(&format!("ono-offer:{}", offer(1)), offer(2))],
        };
        let revision = u32::try_from(self.receipts.len())? + 1;
        let project = Project::Mine.id();
        let receipt =
            self.repository
                .publish(&project, revision, offers, brings.then_some("mac:s"))?;
        self.receipts.push(receipt);
        Ok(())
    }

    fn damages(&mut self, how: Damage) -> Done<()> {
        let last = self.receipts.last().map(|receipt| &receipt.tip);
        match if how == Damage::Sound {
            self.damage
        } else {
            how
        } {
            Damage::Sound => {}
            Damage::WentBack => {
                let first = &self.receipts.first().ok_or("no revision")?.tip;
                let to = if how == Damage::Sound {
                    last.ok_or("no revision")?
                } else {
                    first
                };
                self.repository.set(&Project::Mine.id(), &to.position)?;
            }
            Damage::Broken => {
                let last = &last.ok_or("no revision")?.position;
                self.repository.hide(last, how == Damage::Broken)?;
            }
            Damage::Dumb => self.repository.goes(how == Damage::Dumb)?,
        }
        self.damage = how;
        Ok(())
    }

    fn whose(&self, by: Caller) -> Result<ProjectId, Untold> {
        let server = match by {
            Caller::Agent => "the agent's server",
            Caller::Below => "the script's server",
            Caller::Stranger => "the stranger's server",
        };
        let process = ProcessIdentity::of(self.family.pid(server));
        let caller = process.map(Chain::of).unwrap_or_default();
        let (session, project) = handoff::whose(&self.host.log, &self.roots, &caller)?;
        assert_eq!(session, "s");
        Ok(project)
    }

    /// The last revision that there ever was.
    fn wake(&self) -> Done<(Revision, Digest)> {
        let tip = &self.receipts.last().ok_or("no revision")?.tip;
        Ok((tip.revision, tip.record.clone()))
    }

    fn asks_for_status(&mut self, by: Caller, wake: bool, meanwhile: Meanwhile) -> Done<()> {
        let known = match wake {
            true => vec![self.wake()?],
            false => vec![],
        };
        let known = known
            .into_iter()
            .map(|(revision, record)| Known { revision, record });
        let scope = Scope::try_from(SCOPE)?;
        self.world.get_mut().meanwhile = meanwhile;
        let found = self.whose(by).and_then(|project| {
            let store = handoff::open(&self.dir.0, &project)?;
            let store = Watched(&store, &self.world);
            let mut ono = Asked(&self.world, project.clone());
            let mut adapter = self.setup.asking(&project);
            handoff::status(
                &store,
                &project,
                &scope,
                known.collect(),
                &mut ono,
                &mut adapter,
            )
        });
        self.answer = Answer::status(found)?;
        // If the call did not get so far.
        self.world.get_mut().happens();
        if meanwhile == Meanwhile::Moves {
            self.is_told()?;
        }
        Ok(())
    }

    fn asks_what_is_pending(&mut self, by: Caller, wake: bool, of_another: bool) -> Done<()> {
        let mut known = vec![];
        if wake {
            let (revision, record) = self.wake()?;
            let task = Scope::try_from(SCOPE)?;
            known.push(KnownOf {
                task,
                revision,
                record,
            });
        }
        if of_another {
            known.push(KnownOf {
                task: Scope::try_from(WOKEN)?,
                revision: Revision::FIRST,
                record: offer(1),
            });
        }
        let found = self.whose(by).and_then(|project| {
            let store = handoff::open(&self.dir.0, &project)?;
            let mut ono = Asked(&self.world, project.clone());
            let mut adapter = self.setup.asking(&project);
            handoff::pending(&store, &project, known, &mut ono, &mut adapter)
        });
        self.answer = Answer::list(found)?;
        Ok(())
    }

    /// Whether the model lets anything happen in the middle of this call.
    fn gets_to_ono(&self, by: Caller, wake: bool) -> bool {
        let is_heard = by == Caller::Agent && self.lives && self.told.is_some();
        let is_readable = match (self.told, self.damage) {
            (_, Damage::Dumb) => false,
            (Some(Project::Other), _) => true,
            (_, Damage::Broken) => false,
            (_, Damage::WentBack) => !wake,
            (_, Damage::Sound) => !self.receipts.is_empty(),
        };
        is_heard && self.is_named && is_readable
    }
    fn has_wake(&self) -> bool {
        !self.receipts.is_empty() && self.told != Some(Project::Other)
    }

    fn step(&mut self, action: &str, args: &[Value]) -> Done<bool> {
        let (project, link, delivered) = {
            let world = self.world.get_mut();
            (world.project, world.link, world.delivered)
        };
        self.answer = match action {
            "asks_for_status" => {
                let (by, wake, meanwhile) = (arg(args, 0)?, arg(args, 1)?, arg(args, 2)?);
                let is_free = meanwhile == Meanwhile::Quiet
                    || self.gets_to_ono(by, wake) && link == Link::Connected;
                if wake && !self.has_wake()
                    || !is_free
                    || meanwhile == Meanwhile::Delivers && delivered
                {
                    return Ok(false);
                }
                self.asks_for_status(by, wake, meanwhile)?;
                return Ok(true);
            }
            "asks_what_is_pending" => {
                let wake = arg(args, 1)?;
                if wake && !self.has_wake() {
                    return Ok(false);
                }
                self.asks_what_is_pending(arg(args, 0)?, wake, arg(args, 2)?)?;
                return Ok(true);
            }
            "publishes" if self.damage == Damage::Sound && self.receipts.len() < 2 => {
                self.publishes(arg(args, 0)?, arg(args, 1)?)?;
                Answer::Silence
            }
            "is_damaged" => {
                let how = arg(args, 0)?;
                let is_possible = match how {
                    Damage::Sound | Damage::Dumb => true,
                    Damage::WentBack => self.receipts.len() == 2,
                    Damage::Broken => !self.receipts.is_empty(),
                };
                let is_new = how == Damage::Sound || self.damage == Damage::Sound;
                if how == self.damage || !is_possible || !is_new {
                    return Ok(false);
                }
                self.damages(how)?;
                Answer::Silence
            }
            "a_person_names_the_store" => {
                let is_named = arg(args, 0)?;
                if is_named == self.is_named {
                    return Ok(false);
                }
                self.names_the_store(is_named)?;
                Answer::Silence
            }
            "session_ends" if self.lives => {
                let exit = ono_rex::Change::ChildExited {
                    exit_code: 0,
                    error: None,
                };
                self.host.log.change("s", exit, &self.host.time)?;
                self.lives = false;
                Answer::Silence
            }
            "another_opens" if !self.lives => {
                self.opens()?;
                Answer::Silence
            }
            "session_moves" => {
                let to = match arg(args, 0)? {
                    Maybe::Some(project) => Some(project),
                    Maybe::None => None,
                };
                if !self.lives || to == project {
                    return Ok(false);
                }
                self.world.get_mut().project = to;
                if link != Link::Offline {
                    self.is_told()?;
                }
                Answer::Silence
            }
            "the_link_is" => {
                let to = arg(args, 0)?;
                if to == link {
                    return Ok(false);
                }
                self.world.get_mut().link = to;
                if to != Link::Offline {
                    self.is_told()?;
                }
                Answer::Silence
            }
            "ono_delivers" if !delivered => {
                self.world.get_mut().delivered = true;
                Answer::Silence
            }
            _ => return Ok(false),
        };
        Ok(true)
    }
}

fn arg<T: DeserializeOwned>(args: &[Value], at: usize) -> Done<T> {
    Ok(T::deserialize(args.get(at).ok_or("too few arguments")?)?)
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Order {
    Reset,
    Step {
        action: String,
        #[serde(default)]
        args: Vec<Value>,
    },
    Quit,
}

fn main() -> Done<()> {
    if run_as_kin() {
        return Ok(());
    }
    let model = std::env::args().nth(1).unwrap_or_default();
    let mut driver = Driver::new()?;
    for line in io::stdin().lock().lines() {
        let took = match serde_json::from_str(&line?)? {
            Order::Quit => break,
            Order::Reset => {
                driver.reset()?;
                driver.begins(&model)?;
                true
            }
            Order::Step { action, args } => {
                driver.step(action.rsplit("::").next().unwrap_or(&action), &args)?
            }
        };
        let outcome = if took { "took" } else { "refused" };
        let state = json!({"answer": driver.answer});
        println!("{}", json!({"outcome": outcome, "state": state}));
    }
    Ok(())
}
