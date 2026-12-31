//! Drives specs/handoff-entries.spock. The first model goes through the JSON
//! boundary. The second uses a bare repository and damages its actual files.
use ono_handoff::git::{GitStore, inbox::ref_of};
use ono_handoff::inbox::{Answer, Decision, Delivery, Entry, Offer, Request, Verdict, Write};
use ono_handoff::names::{Digest, Role};
use ono_handoff::store::Trouble;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::io::{self, BufRead};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn id(digit: &str) -> Result<Digest> {
    Ok(digit.repeat(64).try_into()?)
}

fn request(write: Write) -> Result<Request> {
    Ok(Request {
        project: "Sample".try_into()?,
        task: "check".try_into()?,
        operation: "operation-a".try_into()?,
        text: "one".into(),
        write,
    })
}

fn offer() -> Result<Request> {
    request(Write::Offer(Offer::New {
        home: "eng".to_owned().try_into()?,
        role: Role::Orchestrator,
    }))
}

fn result() -> Result<Request> {
    request(Write::Result {
        head: id("1")?,
        offer: id("2")?,
        challenges: vec![id("3")?, id("4")?],
        deliveries: vec![id("5")?, id("6")?],
    })
}

fn answer() -> Result<Request> {
    request(Write::Answer(Answer::Deliveries {
        deliveries: vec![
            Decision {
                delivery: id("5")?,
                verdict: Verdict::Taken,
            },
            Decision {
                delivery: id("6")?,
                verdict: Verdict::SentBack,
            },
        ],
    }))
}

fn pair(field: &str) -> Result<(Request, Request)> {
    let before = match field {
        "Role" | "Home" => offer()?,
        "Verdict" | "Decisions" => answer()?,
        "Correction" => request(Write::Deliver(Delivery::Correction {
            offer: id("1")?,
            previous: id("2")?,
        }))?,
        "Target" => request(Write::Challenge {
            target: id("1")?,
            role: Role::Orchestrator,
        })?,
        "Tool" => request(Write::Accept {
            head: id("1")?,
            challenges: vec![],
        })?,
        _ => result()?,
    };
    let mut after = before.clone();
    match (field, &mut after.write) {
        ("Project", _) => after.project = "sample".try_into()?,
        ("Task", _) => after.task = "other".try_into()?,
        ("Operation", _) => after.operation = "operation-b".try_into()?,
        ("Text", _) => after.text.push(' '),
        ("Tool", write) => {
            *write = Write::Decline {
                head: id("1")?,
                challenges: vec![],
            }
        }
        ("Role", Write::Offer(Offer::New { role, .. })) => *role = "lead".to_owned().try_into()?,
        ("Home", Write::Offer(Offer::New { home, .. })) => *home = "lead".to_owned().try_into()?,
        ("Head", Write::Result { head, .. }) => *head = id("9")?,
        ("Offer", Write::Result { offer, .. }) => *offer = id("9")?,
        ("Correction", Write::Deliver(Delivery::Correction { previous, .. })) => {
            *previous = id("9")?
        }
        ("Target", Write::Challenge { target, .. }) => *target = id("9")?,
        ("Challenges", Write::Result { challenges, .. }) => challenges.push(id("9")?),
        ("Deliveries", Write::Result { deliveries, .. }) => deliveries.push(id("9")?),
        ("Verdict", Write::Answer(Answer::Deliveries { deliveries })) => {
            deliveries.first_mut().ok_or("no verdict")?.verdict = Verdict::SentBack;
        }
        ("Questions", Write::Result { challenges, .. }) => challenges.reverse(),
        ("Handins", Write::Result { deliveries, .. }) => deliveries.reverse(),
        ("Decisions", Write::Answer(Answer::Deliveries { deliveries })) => deliveries.reverse(),
        _ => return Err(format!("unknown field {field}").into()),
    }
    Ok((before, after))
}

// Raw fields only for requests that no valid type can express.
fn malformed(problem: &str) -> Result<Value> {
    let request = match problem {
        "MissingRole" | "BothOffers" => offer()?,
        "Mixed" | "NoVerdict" | "NoAnswer" | "TwoVerdicts" => answer()?,
        "Empty" => request(Write::Answer(Answer::Challenges { challenges: vec![] }))?,
        _ => result()?,
    };
    let mut value = serde_json::to_value(request)?;
    let write = value["write"].as_object_mut().ok_or("no fields")?;
    match problem {
        "Extra" => {
            write.insert("session".into(), "invented".into());
        }
        "BothOffers" => {
            write.insert("head".into(), serde_json::to_value(id("1")?)?);
        }
        "MissingRole" => {
            write.remove("as");
        }
        "MissingHead" => {
            write.remove("head");
        }
        "Twice" => {
            write.insert(
                "challenges".into(),
                serde_json::to_value([id("3")?, id("3")?])?,
            );
        }
        "Repeated" => {
            write.insert(
                "deliveries".into(),
                serde_json::to_value([id("5")?, id("5")?])?,
            );
        }
        "Mixed" => {
            write.insert("challenges".into(), serde_json::to_value([id("3")?])?);
        }
        "NoVerdict" => {
            write.insert("deliveries".into(), Value::Array(vec![]));
        }
        "NoAnswer" => {
            write.remove("deliveries");
        }
        "TwoVerdicts" => {
            value["write"]["deliveries"][1]["delivery"] = serde_json::to_value(id("5")?)?
        }
        "Empty" => {}
        _ => return Err(format!("unknown invalid request {problem}").into()),
    }
    Ok(value)
}

#[derive(Serialize)]
enum Comparison {
    Equal,
    Different,
    Refused,
}

fn compare(action: &str, arg: &str) -> Result<Comparison> {
    if action == "malformed" {
        return Ok(
            if serde_json::from_value::<Entry>(malformed(arg)?).is_err() {
                Comparison::Refused
            } else {
                Comparison::Different
            },
        );
    }
    let fingerprint = |r| -> Result<Digest> {
        let entry: Entry = serde_json::from_slice(&serde_json::to_vec(&r)?)?;
        Ok(entry.digest()?)
    };
    let (a, b) = pair(arg)?;
    Ok(if fingerprint(a)? == fingerprint(b)? {
        Comparison::Equal
    } else {
        Comparison::Different
    })
}

struct Directory(PathBuf);

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone, Copy, Deserialize, PartialEq, Serialize)]
enum File {
    Missing,
    Whole,
    Corrupt,
    Wrong,
    InvalidRef,
}

#[derive(Serialize)]
enum Read {
    Absent,
    Found,
    Damaged,
    Other,
}

struct Local {
    repo: Directory,
    store: GitStore,
    entry: Entry,
    sibling: Entry,
    other: Entry,
    file: File,
    stored: bool,
    isolated: bool,
}

impl Local {
    fn new() -> Result<Self> {
        let path = PathBuf::from("target").join(format!("inbox-drive-{}.git", std::process::id()));
        fs::create_dir(&path)?;
        let repo = Directory(path);
        let init = Command::new("git")
            .args(["init", "-q", "--bare"])
            .arg(&repo.0)
            .status()?;
        if !init.success() {
            return Err("git init failed".into());
        }
        let store = GitStore::open(&repo.0)?;
        let entry = Entry::try_from(offer()?)?;
        let sibling = Entry::try_from(Request {
            operation: "operation-b".try_into()?,
            ..offer()?
        })?;
        let other = Entry::try_from(Request {
            project: "sample".try_into()?,
            ..offer()?
        })?;
        store.store_entry(&sibling)?;
        store.store_entry(&other)?;
        Ok(Self {
            repo,
            store,
            entry,
            sibling,
            other,
            file: File::Missing,
            stored: false,
            isolated: true,
        })
    }

    fn path(&self, entry: &Entry) -> Result<PathBuf> {
        Ok(self
            .repo
            .0
            .join(ref_of(&entry.request().project, &entry.digest()?)))
    }

    fn act(&mut self, action: &str, arg: Option<&Value>) -> Result<bool> {
        let project = &self.entry.request().project;
        let digest = self.entry.digest()?;
        let path = self.path(&self.entry)?;
        match action {
            "store" => {
                let locked = arg.and_then(Value::as_bool).ok_or("no lock argument")?;
                let lock = path.with_extension("lock");
                if locked {
                    fs::write(&lock, b"held")?;
                }
                self.stored = self.store.store_entry(&self.entry) == Ok(digest);
                if locked {
                    if fs::read(&lock)? != b"held" {
                        return Err("lost somebody else's lock".into());
                    }
                    fs::remove_file(lock)?;
                }
            }
            "damage" if self.file == File::Whole => {
                let how: File = serde_json::from_value(arg.ok_or("missing fault")?.clone())?;
                match how {
                    File::Whole => return Ok(false),
                    File::Missing => fs::remove_file(path)?,
                    File::Wrong => {
                        fs::copy(self.path(&self.sibling)?, path)?;
                    }
                    File::InvalidRef => fs::write(path, b"broken")?,
                    File::Corrupt => {
                        let id = fs::read_to_string(path)?;
                        let (dir, name) = id.trim().split_at_checked(2).ok_or("short id")?;
                        let blob = self.repo.0.join("objects").join(dir).join(name);
                        fs::set_permissions(&blob, fs::Permissions::from_mode(0o644))?;
                        fs::write(blob, b"broken")?;
                    }
                }
                self.file = how;
            }
            "look" => {
                let mut wanted = vec![self.sibling.digest()?];
                if self.file != File::Missing {
                    wanted.push(digest);
                }
                wanted.sort();
                let other_project = &self.other.request().project;
                // The other entry is intact, and even its digest is right.
                // This ref's project is the only thing wrong.
                let foreign = self.other.digest()?;
                let alias = self.repo.0.join(ref_of(project, &foreign));
                fs::copy(self.path(&self.other)?, &alias)?;
                let misplaced = self.store.entry(project, &foreign);
                fs::remove_file(alias)?;
                self.isolated = matches!(misplaced, Err(Trouble::Broken { .. }))
                    && self.store.entry_digests(project)? == wanted
                    && self.store.entry_digests(other_project)? == [self.other.digest()?]
                    && self.store.entry(project, &self.sibling.digest()?)? == self.sibling
                    && self.store.entry(other_project, &self.other.digest()?)? == self.other;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn view(&mut self) -> Result<View> {
        let read = match self
            .store
            .entry(&self.entry.request().project, &self.entry.digest()?)
        {
            Ok(entry) if entry == self.entry => {
                self.file = File::Whole;
                Read::Found
            }
            Ok(_) => Read::Other,
            Err(Trouble::Nothing) => {
                self.file = File::Missing;
                Read::Absent
            }
            Err(Trouble::Broken { .. }) => Read::Damaged,
            Err(other) => return Err(other.into()),
        };
        Ok(View::Local {
            read,
            file: self.file,
            stored: self.stored,
            isolated: self.isolated,
        })
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Asked {
    Reset,
    Step {
        action: String,
        #[serde(default)]
        args: Vec<Value>,
    },
    Quit,
}

#[derive(Serialize)]
#[serde(untagged)]
enum View {
    Forms {
        result: Comparison,
    },
    Local {
        read: Read,
        file: File,
        stored: bool,
        isolated: bool,
    },
}

#[derive(Serialize)]
struct Reply {
    outcome: &'static str,
    state: View,
}

fn main() -> Result<()> {
    let forms = std::env::args().nth(1).as_deref() == Some("forms");
    let mut local = None;
    for line in io::stdin().lock().lines() {
        let mut took = true;
        let state = match serde_json::from_str(&line?)? {
            Asked::Quit => break,
            Asked::Reset if forms => View::Forms {
                result: Comparison::Equal,
            },
            Asked::Reset => {
                drop(local.take());
                local.insert(Local::new()?).view()?
            }
            Asked::Step { action, args } => {
                let name = action.rsplit("::").next().ok_or("no action")?;
                if forms {
                    let arg = args
                        .first()
                        .and_then(Value::as_str)
                        .ok_or("missing field")?;
                    View::Forms {
                        result: compare(name, arg)?,
                    }
                } else {
                    let driver = local.as_mut().ok_or("no repository")?;
                    took = driver.act(name, args.first())?;
                    driver.view()?
                }
            }
        };
        println!(
            "{}",
            serde_json::to_string(&Reply {
                outcome: if took { "took" } else { "refused" },
                state
            })?
        );
    }
    Ok(())
}
