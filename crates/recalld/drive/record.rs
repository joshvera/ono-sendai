//! Drives the real record for the `…_drive` and `shipped_…` tests of
//! specs/recalld.spock. The harness's side is played here. Everything else is
//! looked up where it is, and nothing is reported that was not seen: a field is
//! left out at a point where it cannot be.
#[path = "../tests/support/mod.rs"]
mod support;

mod cleans;
mod disk;
mod family;
mod files;
mod names;
mod store;
mod trouble;
mod writer;

use recalld::Result;
use serde::Deserialize;
use serde_json::{Value as Json, json};
use std::{
    env,
    io::{self, BufRead},
    path::Path,
};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Request {
    Reset { run: u64 },
    Step { action: String, args: Json },
    Quit,
}

/// One of the models. A new one is made for each run.
trait Drive {
    fn step(&mut self, action: &str, args: Json) -> Result<()>;
    fn state(&mut self) -> Result<Json>;
    /// What only follows from the steps. It is the same at each start.
    fn history(&self) -> Json;
}

fn begin(model: &str, run: u64) -> Result<Box<dyn Drive>> {
    Ok(match model {
        "store" => Box::new(store::Store::new(run % 2 == 1)?),
        "files" => Box::new(files::Files::new()?),
        "cleans" => Box::new(cleans::Cleans::new(run % 4)?),
        "names" => Box::new(names::Names::new()?),
        "trouble" => Box::new(trouble::Trouble::new()?),
        "family" => Box::new(family::Family::new()?),
        _ => return Err("unknown model".into()),
    })
}

/// The history fills in what cannot be seen at the start. It has a map whole, if
/// only a part of it was seen.
fn both(mut state: Json, more: Json) -> Result<Json> {
    let (Json::Object(fields), Json::Object(more)) = (&mut state, more) else {
        return Err("not a state".into());
    };
    fields.retain(|field, _| {
        field
            .split_once('[')
            .is_none_or(|(whole, _)| !more.contains_key(whole))
    });
    for (field, value) in more {
        fields.entry(field).or_insert(value);
    }
    Ok(state)
}

fn unknown<T>(action: &str) -> Result<T> {
    Err(format!("unknown step {action}").into())
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let model = match &args[..] {
        [writer, home] if writer == "writer" => return writer::run(Path::new(home)),
        [model] => model,
        _ => return Err("usage: record MODEL".into()),
    };
    let mut drive: Option<Box<dyn Drive>> = None;
    for line in io::stdin().lock().lines() {
        let state = match serde_json::from_str(&line?)? {
            Request::Quit => break,
            Request::Reset { run } => {
                let drive = drive.insert(begin(model, run)?);
                both(drive.state()?, drive.history())?
            }
            Request::Step { action, args } => {
                let drive = drive.as_mut().ok_or("no reset yet")?;
                let (_, action) = action.split_once("::").ok_or("no part")?;
                drive.step(action, args)?;
                drive.state()?
            }
        };
        println!("{}", json!({"outcome":"took","state":state}));
    }
    Ok(())
}
