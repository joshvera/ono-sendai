//! For `Asking` in `specs/handoff-answers.spock` and `Runs` in `specs/handoff-adapter.spock`: what onod makes of what a project's
//! adapter says, and how many of them run at a time.
//!
//! Real are the approval, the copy, the program with its pipes, onod's way to run it, the facts that it makes of an answer, and what
//! the crate makes of those. The driver says when the program writes and what, which clock ono has, and when a call comes. Who sets an
//! adapter is in `crates/ono/examples/handoff_approval.rs`. That hooks are answered while one hangs is in `tests/handoff.rs`, since it
//! needs a whole onod.
#[path = "../tests/common/adapters.rs"]
mod adapters;
#[path = "handoff_adapter/asking.rs"]
mod asking;
#[path = "handoff_adapter/runs.rs"]
mod runs;

use ono_handoff::names::{Digest, ProjectId};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, BufRead},
    path::{Path, PathBuf},
    process,
    time::{Duration, Instant},
};

type Failure = Box<dyn std::error::Error + Send + Sync>;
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

/// One of the two models.
trait Driven {
    fn step(&mut self, action: &str, args: &[Value]) -> Done<bool>;
    fn told(&mut self) -> Done<Value>;
}

fn arg<T: DeserializeOwned>(args: &[Value], at: usize) -> Done<T> {
    Ok(T::deserialize(args.get(at).ok_or("too few arguments")?)?)
}

/// For threads that a step leaves behind.
fn kept<T>(value: T) -> &'static T {
    Box::leak(Box::new(value))
}

fn digest() -> Digest {
    Digest::of(b"text")
}
fn project(id: &str) -> Done<ProjectId> {
    Ok(ProjectId::try_from(id)?)
}

/// Whether it was so before the time was over.
fn until(limit: Duration, mut is_so: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + limit;
    loop {
        if is_so() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// By the number that a program has written into this file.
fn is_alive(pid: &Path) -> bool {
    let Some(pid) = number(pid) else {
        return false;
    };
    // SAFETY: signal 0 only asks.
    unsafe { libc::kill(pid, 0) == 0 }
}
/// None until it is written whole.
fn number(pid: &Path) -> Option<libc::pid_t> {
    let text = fs::read_to_string(pid).ok()?;
    text.strip_suffix('\n')?.parse().ok()
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Order {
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

fn begin(model: &str, root: PathBuf, seed: u64) -> Done<Box<dyn Driven>> {
    fs::create_dir(&root)?;
    Ok(match model {
        "asking" | "asking_one_that_only_answers" => {
            Box::new(asking::Machine::new(root, 2, 2, seed)?)
        }
        "asking_three_questions" => Box::new(asking::Machine::new(root, 3, 2, seed)?),
        "asking_one_that_never_answers" => Box::new(asking::Machine::new(root, 2, 0, seed)?),
        "driven_runs" | "driven_runs_whose_callers_hang_up" => {
            Box::new(runs::Machine::new(root, 1, seed)?)
        }
        "driven_runs_of_which_two_hang" => Box::new(runs::Machine::new(root, 2, seed)?),
        "two_waiters" => Box::new(runs::Machine::new(root, 0, seed)?),
        _ => return Err(format!("there is no driver for {model}").into()),
    })
}

fn main() -> Done<()> {
    let model = env::args().nth(1).unwrap_or_default();
    let all = env::temp_dir().join(format!("onod-adapter-{}", process::id()));
    fs::create_dir(&all)?;
    let done = drive(&model, &all);
    fs::remove_dir_all(&all)?;
    done
}

fn drive(model: &str, all: &Path) -> Done<()> {
    let mut driven: Option<Box<dyn Driven>> = None;
    let mut number = 0;
    for line in io::stdin().lock().lines() {
        let took = match serde_json::from_str(&line?)? {
            Order::Quit => break,
            Order::Reset { seed } => {
                // Its programs end with it.
                drop(driven.take());
                number += 1;
                driven = Some(begin(model, all.join(number.to_string()), seed)?);
                true
            }
            Order::Step { action, args } => {
                let driven = driven.as_mut().ok_or("a step before the first reset")?;
                driven.step(action.rsplit("::").next().unwrap_or(&action), &args)?
            }
        };
        let driven = driven.as_mut().ok_or("nothing was reset")?;
        let outcome = if took { "took" } else { "refused" };
        println!("{}", json!({"outcome": outcome, "state": driven.told()?}));
    }
    Ok(())
}
