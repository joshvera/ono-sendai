//! Drive config writes against a real file shared with a person and another writer.
#[path = "../tests/common/mod.rs"]
mod common;

use common::Directory;
use onod::config::{self, Config, HistoryExport, Revision};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, BufRead},
};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Request {
    Reset,
    Step { action: Action },
    Quit,
}

#[derive(Deserialize)]
enum Action {
    #[serde(rename = "Config::begin")]
    Begin,
    #[serde(rename = "Config::opt_out")]
    OptOut,
    #[serde(rename = "Config::lock")]
    Lock,
    #[serde(rename = "Config::link")]
    Link,
    #[serde(rename = "Config::save")]
    Save,
}

#[derive(Default, Serialize)]
struct State {
    pending: bool,
    edited: bool,
    saw_edit: bool,
    locked: bool,
    linked: bool,
    saw_link: bool,
    off: bool,
    trusted: bool,
    conflict: bool,
}

#[derive(Serialize)]
struct Reply<'a> {
    outcome: &'static str,
    state: &'a State,
}

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

struct Rig {
    dir: Directory,
    draft: Option<(Config, Revision)>,
    lock: Option<fs::File>,
    state: State,
}

impl Rig {
    fn new() -> Result<Self> {
        let dir = Directory::create();
        fs::write(
            config::file(&dir.0),
            serde_json::to_vec(&Config::default())?,
        )?;
        Ok(Self {
            dir,
            draft: None,
            lock: None,
            state: State::default(),
        })
    }

    fn step(&mut self, action: Action, overwrite: bool) -> Result<&'static str> {
        let dir = &self.dir.0;
        let file = config::file(dir);
        match action {
            Action::Begin if self.draft.is_none() && !self.state.trusted => {
                let (mut config, revision) = Config::edit(dir)?;
                self.state.saw_edit = config.history.is_some();
                self.state.saw_link = config.path.is_some();
                self.state.conflict = false;
                config.trusted_roots.push("/work".into());
                self.draft = Some((config, revision));
            }
            Action::OptOut if !self.state.edited => {
                let mut config = Config::load(dir)?;
                config.history = Some(HistoryExport {
                    viewer: false,
                    mcp: false,
                });
                fs::write(file, serde_json::to_vec(&config)?)?;
                self.state.edited = true;
            }
            Action::Lock if self.lock.is_none() && !self.state.linked && !self.state.trusted => {
                let lock = fs::File::create(dir.join("config.json.lock"))?;
                lock.try_lock()?;
                self.lock = Some(lock);
            }
            Action::Link => {
                let Some(lock) = self.lock.take() else {
                    return Ok("refused");
                };
                // No step can interleave while the real second save takes the lock.
                lock.unlock()?;
                let (mut config, revision) = Config::edit_locked(dir)?;
                config.path = Some("/programs".into());
                revision.save(&config)?;
            }
            Action::Save => {
                let Some((config, revision)) = self.draft.take() else {
                    return Ok("refused");
                };
                if overwrite {
                    fs::write(file, serde_json::to_vec(&config)?)?;
                } else {
                    self.state.conflict = revision.save(&config).is_err();
                }
            }
            _ => return Ok("refused"),
        }
        self.state.pending = self.draft.is_some();
        self.state.locked = self.lock.is_some();
        let disk = Config::load(dir)?;
        self.state.linked = disk.path.is_some();
        self.state.off = disk.history.is_some_and(|choice| choice.is_off());
        self.state.trusted = disk.trusted_roots.contains(&"/work".into());
        Ok("took")
    }
}

fn main() -> Result<()> {
    let overwrite = std::env::args().nth(1).as_deref() == Some("--overwrite");
    let mut rig = Rig::new()?;
    for line in io::stdin().lock().lines() {
        let outcome = match serde_json::from_str(&line?)? {
            Request::Reset => {
                rig = Rig::new()?;
                "took"
            }
            Request::Step { action } => rig.step(action, overwrite)?,
            Request::Quit => break,
        };
        println!(
            "{}",
            serde_json::to_string(&Reply {
                outcome,
                state: &rig.state
            })?
        );
    }
    Ok(())
}
