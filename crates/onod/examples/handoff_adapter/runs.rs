//! `Runs`: calls for three projects, each in a thread of its own, with real time limits.
//!
//! A step of the model's time is `STEP` for onod. What onod does by itself it does at once, and the model a step later: then the
//! driver looks whether it has really happened, by the process ID that a program wrote and by what the call returned. If it has not,
//! it refuses the step. If something has happened that the model forbids, it takes it.
use crate::{Done, Driven, Maybe, adapters, arg, digest, is_alive, kept, number, project, until};
use adapters::Setup;
use ono_handoff::{
    adapter::OfContent,
    names::Scope,
    record::{ContentRef, Task},
};
use onod::handoff::adapter::{Asking, Failure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, TryRecvError, channel, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

const STEP: Duration = Duration::from_secs(1);
const LIMIT: u32 = 2;
/// For what should happen at once.
const SOON: Duration = Duration::from_secs(5);
/// For what should not happen at all.
const A_MOMENT: Duration = Duration::from_millis(20);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum Project {
    P,
    Q,
    R,
}
const PROJECTS: [Project; 3] = [Project::P, Project::Q, Project::R];

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Name {
    C1,
    C2,
    C3,
}
const CALLS: [Name; 3] = [Name::C1, Name::C2, Name::C3];

#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
enum Phase {
    NotYet,
    Waits,
    Asks,
    Ends,
    Over,
}

/// What the call returned.
#[derive(Clone, Copy, PartialEq, Debug)]
enum End {
    Answered,
    OutOfTime,
    /// Nobody waited for it.
    Left,
}

struct Call {
    project: Project,
    /// As far as the model is.
    phase: Phase,
    came: Option<Instant>,
    result: Option<Receiver<Result<(), Failure>>>,
    end: Option<End>,
    is_waited_for: Arc<AtomicBool>,
    /// In steps of the model.
    age: u32,
    ran_for: u32,
}

pub struct Machine {
    setup: &'static Setup,
    hanging: BTreeSet<Project>,
    leaves_a_child: Option<Project>,
    calls: BTreeMap<Name, Call>,
    /// All that have come, in that order.
    order: Vec<Name>,
}

impl Machine {
    /// The seed says for whom each call is, who hangs, and who leaves a child behind.
    pub fn new(root: PathBuf, how_many_hang: usize, seed: u64) -> Done<Self> {
        let mut rest = usize::try_from(seed)?;
        let mut next = |count: usize| {
            let one = rest % count;
            rest /= count;
            one
        };
        // By chance alone, two calls for a project that hangs are rare, and so are calls for three projects. Where two hang, only
        // the third can show that they are in nobody's way.
        let kind = if how_many_hang == 2 { 1 } else { next(3) };
        let first = next(3);
        let calls = CALLS.map(|name| {
            let of = match (kind, name) {
                // In two_waiters all three calls are for the same answering project.
                _ if how_many_hang == 0 => 0,
                (0, Name::C1 | Name::C2) => first,
                (1, _) => first + name as usize,
                _ => next(3),
            };
            let call = Call {
                project: PROJECTS[of % 3],
                phase: Phase::NotYet,
                came: None,
                result: None,
                end: None,
                is_waited_for: Arc::new(AtomicBool::new(true)),
                age: 0,
                ran_for: 0,
            };
            (name, call)
        });
        let hanging = (0..how_many_hang).map(|n| PROJECTS[(first + n) % 3]);
        let leaves_a_child = if how_many_hang == 0 {
            None
        } else {
            PROJECTS.get(next(4)).copied()
        };
        let limit = u64::try_from((STEP * LIMIT).as_millis())?;
        let setup = kept(Setup::new(&root).with_limits(600_000, limit));
        let machine = Self {
            setup,
            hanging: hanging.collect(),
            leaves_a_child,
            calls: calls.into(),
            order: vec![],
        };
        for of in PROJECTS {
            setup.set(&of.id()?, &machine.script(of));
        }
        Ok(machine)
    }

    fn file(&self, what: &str, name: Name) -> PathBuf {
        self.setup.root.join(format!("{what}-{}", name.scope()))
    }

    /// It learns from the question which call it is. One that does not hang waits for a word of the driver, as long as there is one.
    fn script(&self, project: Project) -> String {
        let root = self.setup.root.display();
        let child = match self.leaves_a_child == Some(project) {
            // It has both outputs, and is in no group that onod ends.
            true => {
                "perl -MPOSIX -e 'setsid; open F, \">\", $ARGV[0]; print F \"$$\\n\"; close F; sleep 60' \"$root/child-$call\" &\nwhile [ -d \"$root\" ] && [ ! -s \"$root/child-$call\" ]; do sleep 0.01; done"
            }
            false => "",
        };
        let answers = match self.hanging.contains(&project) {
            true => "exec sleep 60",
            false => {
                "while [ -d \"$root\" ] && [ ! -e \"$root/go-$call\" ]; do sleep 0.01; done\nprintf '{\"id\":\"%s\",\"answer\":\"matches\"}\\n' \"$id\""
            }
        };
        format!(
            r#"root='{root}'
read -r line
rest=${{line#*\"id\":\"}}; id=${{rest%%\"*}}
rest=${{line#*\"scope\":\"}}; call=${{rest%%\"*}}
{child}
echo $$ > "$root/pid-$call"
{answers}
cat > /dev/null"#
        )
    }

    fn call(&mut self, name: Name) -> Done<&mut Call> {
        Ok(self.calls.get_mut(&name).ok_or("no such call")?)
    }

    fn comes(&mut self, name: Name) -> Done<bool> {
        let setup = self.setup;
        let call = self.call(name)?;
        if call.came.is_some() {
            return Ok(false);
        }
        let id = call.project.id()?;
        let task = Task {
            project: id.clone(),
            scope: Scope::try_from(name.scope())?,
        };
        let content = ContentRef {
            locator: "notes/a.md".try_into()?,
            sha256: digest(),
        };
        let (tells, told) = channel();
        let (arrived, in_line) = sync_channel(1);
        call.phase = Phase::Waits;
        call.result = Some(told);
        let is_waited_for = Arc::clone(&call.is_waited_for);
        thread::spawn(move || {
            let began = Instant::now();
            let is_waited_for = || {
                // Turns checks for a caller after joining the line, whether waiting or first.
                // This can run under the queue lock, so never block here.
                let _ = arrived.try_send(began);
                is_waited_for.load(Ordering::Relaxed)
            };
            let mut asking = Asking::new(&setup.adapters, &id, &setup.turns, &is_waited_for);
            let answer = asking.ask(&OfContent {
                task: &task,
                content: &content,
            });
            // Nobody hears of an answer before the run is over.
            asking.end();
            let _ = tells.send(answer.map(drop));
        });
        // Spawning two threads in order does not put their calls in that order.
        call.came = Some(in_line.recv_timeout(SOON)?);
        self.order.push(name);
        Ok(true)
    }

    /// Takes the results that are there.
    fn hears(&mut self) -> Done<()> {
        for call in self.calls.values_mut() {
            let Some(result) = &call.result else {
                continue;
            };
            let answer = match result.try_recv() {
                Ok(answer) => answer,
                Err(TryRecvError::Empty) => continue,
                Err(TryRecvError::Disconnected) => return Err("a call panicked".into()),
            };
            call.result = None;
            call.end = Some(match answer.as_ref().map_err(Failure::cause) {
                Ok(()) => End::Answered,
                Err(Failure::OutOfTime | Failure::NoTurn) => End::OutOfTime,
                Err(Failure::NobodyWaits) => End::Left,
                Err(why) => return Err(why.to_string().into()),
            });
        }
        Ok(())
    }

    fn is_running(&self, name: Name) -> bool {
        is_alive(&self.file("pid", name))
    }
    fn has_started(&self, name: Name) -> bool {
        number(&self.file("pid", name)).is_some()
    }
    /// The others for the same project that the model has in one of these phases.
    fn has_another(&self, name: Name, phases: &[Phase]) -> bool {
        let project = self.calls[&name].project;
        let others = self.calls.iter().filter(|(other, _)| **other != name);
        others
            .filter(|(_, call)| call.project == project)
            .any(|(_, call)| phases.contains(&call.phase))
    }
    fn can_start(&self, name: Name) -> bool {
        let call = &self.calls[&name];
        let is_waited_for = call.is_waited_for.load(Ordering::Relaxed);
        is_waited_for && call.age < LIMIT && !self.has_another(name, &[Phase::Asks, Phase::Ends])
    }
    /// Whoever has the project in the model has really let go of it already, so this one may have started. The model is a step behind.
    fn is_ahead(&self, name: Name) -> bool {
        let project = self.calls[&name].project;
        let mut before = self.calls.iter().filter(|(other, call)| {
            **other != name
                && call.project == project
                && matches!(call.phase, Phase::Asks | Phase::Ends)
        });
        let has_ended =
            |(other, call): (&Name, &Call)| call.end.is_some() && !self.is_running(*other);
        before.clone().next().is_some() && before.all(has_ended)
    }
    /// Of those that wait, in the order in which they came.
    fn before(&self, name: Name) -> impl Iterator<Item = Name> {
        let line = self.order.iter().copied();
        line.take_while(move |other| *other != name)
            .filter(|other| self.calls[other].phase == Phase::Waits)
    }

    /// Whether this happens. What the model expects can take a while, and what it forbids gets a moment.
    fn sees(&mut self, wait: Duration, mut happens: impl FnMut(&Self) -> bool) -> Done<bool> {
        let mut trouble = None;
        let is_so = until(wait, || {
            if let Err(error) = self.hears() {
                trouble = Some(error);
                return true;
            }
            happens(self)
        });
        trouble.map_or(Ok(is_so), Err)
    }

    /// Time only goes on while nobody has anything to do but to wait for a program that hangs.
    fn time_goes_on(&mut self) -> Done<bool> {
        let is_due = |name: &Name| {
            let call = &self.calls[name];
            match call.phase {
                Phase::NotYet | Phase::Over => false,
                Phase::Ends => true,
                _ if !call.is_waited_for.load(Ordering::Relaxed) => true,
                Phase::Asks => !self.hanging.contains(&call.project) || call.age >= LIMIT,
                Phase::Waits => {
                    call.age >= LIMIT || !self.has_another(*name, &[Phase::Asks, Phase::Ends])
                }
            }
        };
        let live = |name: &Name| !matches!(self.calls[name].phase, Phase::NotYet | Phase::Over);
        let live: Vec<_> = CALLS.into_iter().filter(live).collect();
        if live.is_empty() || live.iter().any(is_due) {
            return Ok(false);
        }
        for name in live {
            let call = self.call(name)?;
            call.age += 1;
            call.ran_for = match call.phase {
                Phase::Asks => call.ran_for + 1,
                _ => 0,
            };
            let came = call.came.ok_or("it never came")?;
            thread::sleep((STEP * call.age).saturating_sub(came.elapsed()));
        }
        Ok(true)
    }

    /// Until the first call is out of time. What starts only then has waited for that one.
    fn time_left(&self) -> Duration {
        let calls = self.calls.values();
        let live = calls.filter(|call| matches!(call.phase, Phase::Waits | Phase::Asks));
        let left = live
            .filter(|call| call.age < LIMIT)
            .filter_map(|call| Some((STEP * LIMIT).saturating_sub(call.came?.elapsed())));
        left.min().unwrap_or(SOON)
    }

    /// Otherwise a call would really be out of time before the model says so.
    fn is_in_time(&self) -> Done<()> {
        for call in self.calls.values() {
            if let (Some(came), Phase::Waits | Phase::Asks) = (call.came, call.phase)
                && call.age < LIMIT
                && call.is_waited_for.load(Ordering::Relaxed)
                && came.elapsed() + STEP / 6 > STEP * LIMIT
            {
                return Err("this machine is too slow for the limit of a call".into());
            }
        }
        Ok(())
    }
}

impl Name {
    fn scope(self) -> &'static str {
        match self {
            Self::C1 => "c1",
            Self::C2 => "c2",
            Self::C3 => "c3",
        }
    }
}
impl Project {
    fn id(self) -> Done<ono_handoff::names::ProjectId> {
        project(&format!("{self:?}"))
    }
}

impl Driven for Machine {
    fn step(&mut self, action: &str, args: &[Value]) -> Done<bool> {
        self.is_in_time()?;
        if action == "time_goes_on" {
            return self.time_goes_on();
        }
        let name = arg(args, 0)?;
        let (project, phase, age) = {
            let call = self.call(name)?;
            (call.project, call.phase, call.age)
        };
        let to = match action {
            "a_call_comes" => return self.comes(name),
            "its_program_starts" if phase == Phase::Waits => {
                // Those for several projects start at the same moment. The model has them one after the other.
                if self.before(name).any(|other| self.can_start(other)) {
                    return Ok(false);
                }
                self.hears()?;
                if self.is_ahead(name) {
                    return Ok(false);
                }
                let wait = if self.can_start(name) {
                    self.time_left()
                } else {
                    A_MOMENT
                };
                // Another waiter starting first may be a swapped queue or two
                // programs running at once. Keep waiting for this call only
                // while that waiter is still running and this call has not
                // ended; if it stops first, refuse rather than let this call
                // appear to have been first.
                let mut other_started = None;
                let mut other_stopped = false;
                let finished = |all: &Self| {
                    if other_started.is_none() {
                        other_started = all
                            .calls
                            .iter()
                            .find(|(other, call)| {
                                **other != name
                                    && call.phase == Phase::Waits
                                    && call.project == project
                                    && all.has_started(**other)
                            })
                            .map(|(other, _)| *other);
                    }
                    if let Some(other) = other_started
                        && !all.is_running(other)
                    {
                        other_stopped = true;
                        return true;
                    }
                    all.has_started(name) || all.calls[&name].end.is_some()
                };
                if !self.sees(wait, finished)? || other_stopped || !self.has_started(name) {
                    return Ok(false);
                }
                Phase::Asks
            }
            "it_is_answered" if phase == Phase::Asks && !self.hanging.contains(&project) => {
                // "go" creates an answer. A disabled probe must not race a
                // hang-up against a program already polling for that answer.
                // Only it_leaves_with_its_caller observes actual NobodyWaits.
                if !self.calls[&name].is_waited_for.load(Ordering::Relaxed) {
                    return Ok(false);
                }
                fs::write(self.file("go", name), "")?;
                if !self.sees(SOON, |all| all.calls[&name].end == Some(End::Answered))? {
                    return Ok(false);
                }
                Phase::Ends
            }
            "it_runs_out_of_time" if matches!(phase, Phase::Waits | Phase::Asks) => {
                let is_out = |all: &Self| all.calls[&name].end == Some(End::OutOfTime);
                // Its time is over already. Another step later it would be too late.
                let wait = if age >= LIMIT { STEP / 2 } else { A_MOMENT };
                if !self.sees(wait, is_out)? {
                    return Ok(false);
                }
                match phase {
                    Phase::Asks => Phase::Ends,
                    _ => Phase::Over,
                }
            }
            // As `onod` sees that a connection has ended. Whether it does is in `tests/handoff.rs`.
            "its_caller_hangs_up" if matches!(phase, Phase::Waits | Phase::Asks) => {
                let call = self.call(name)?;
                return Ok(age < LIMIT && call.is_waited_for.swap(false, Ordering::Relaxed));
            }
            "it_leaves_with_its_caller" if matches!(phase, Phase::Waits | Phase::Asks) => {
                let has_hung_up = !self.calls[&name].is_waited_for.load(Ordering::Relaxed);
                // Another step later others could be out of time.
                let wait = if has_hung_up { STEP / 2 } else { A_MOMENT };
                if !self.sees(wait, |all| all.calls[&name].end == Some(End::Left))? {
                    return Ok(false);
                }
                match phase {
                    Phase::Asks => Phase::Ends,
                    _ => Phase::Over,
                }
            }
            "its_program_has_ended" if phase == Phase::Ends => {
                if !self.sees(SOON, |all| !all.is_running(name))? {
                    return Ok(false);
                }
                Phase::Over
            }
            _ => return Ok(false),
        };
        self.call(name)?.phase = to;
        Ok(true)
    }

    fn told(&mut self) -> Done<Value> {
        let phase = |name: &Name| self.calls[name].phase;
        let line: Vec<_> = self
            .order
            .iter()
            .filter(|name| phase(name) == Phase::Waits)
            .collect();
        // Two for one project at the same moment are told in any case.
        let is_beside = |name: Name| {
            let others = CALLS.into_iter().filter(|other| *other != name);
            self.is_running(name)
                && others
                    .filter(|other| self.calls[other].project == self.calls[&name].project)
                    .any(|other| self.is_running(other))
        };
        let alive: Vec<_> = CALLS
            .into_iter()
            .filter(|name| matches!(phase(name), Phase::Asks | Phase::Ends) || is_beside(*name))
            .collect();
        let calls: BTreeMap<_, _> = self
            .calls
            .iter()
            .map(|(name, call)| {
                let told = json!({
                    "project": call.project,
                    "phase": call.phase,
                    "age": call.age,
                    "ran_for": call.ran_for,
                    "was_answered": matches!(call.phase, Phase::Ends | Phase::Over)
                        && call.end == Some(End::Answered),
                    "is_left": !call.is_waited_for.load(Ordering::Relaxed),
                });
                (name, told)
            })
            .collect();
        Ok(json!({
            "hanging": self.hanging,
            "leaves_a_child": Maybe::from(self.leaves_a_child),
            "calls": calls,
            "line": line,
            "alive": alive,
        }))
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        for name in CALLS {
            let _ = fs::write(self.file("go", name), "");
        }
        for call in self.calls.values() {
            if let Some(result) = &call.result {
                let _ = result.recv_timeout(SOON);
            }
        }
        // The children are in no group of onod's, so they are the driver's to end. A program is still there only by a fault of onod.
        for name in CALLS {
            let programs = ["child", "pid"].map(|what| self.file(what, name));
            for program in programs.iter().filter(|program| is_alive(program)) {
                if let Some(program) = number(program) {
                    // SAFETY: the driver's own program wrote this number a moment ago, and it is still there.
                    unsafe { libc::kill(program, libc::SIGKILL) };
                }
            }
        }
    }
}
