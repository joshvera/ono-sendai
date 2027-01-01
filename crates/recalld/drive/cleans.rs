use crate::{
    Drive,
    disk::{Disk, pairs},
    support::{Home, VALUE, named},
    unknown,
    writer::{Ask, At, Writer},
};
use ono_harnesses::history::redact::RULES;
use recalld::Result;
use rusqlite::{Connection, OpenFlags, config::DbConfig, params};
use serde_json::{Value as Json, from_value, json};
use std::{fs, path::PathBuf};

const SESSION: &str = "claude-clean";
const TRANSCRIPT: &str = ".claude/projects/-work/clean.jsonl";
/// Which source each line is in. The names are the record's.
const SPOTS: [(&str, &str); 2] = [("NamesIt", "0"), ("RepeatsIt", "repeats.txt")];

/// A transcript of Claude Code names the secret, and a long result beside it
/// repeats it. Both are so short that zstd leaves the words in them readable, so
/// what is left of them can be found in the files.
pub struct Cleans {
    /// None if it is not up, or while an older version is.
    writer: Option<Writer>,
    is_newer: bool,
    names: &'static str,
    repeats: &'static str,
    /// The files that the pass which is on has read, and not stored yet.
    unstored: usize,
    /// A command without its answer.
    asked: Option<Asked>,
    said_clean: bool,
    said_forgotten: bool,
    search: Option<Connection>,
    home: Home,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Asked {
    Redact,
    Forget,
}

impl Cleans {
    /// There are four starts. In two of them there is a line from before.
    pub fn new(start: u64) -> Result<Self> {
        let home = Home::new();
        // It makes the database.
        drop(Writer::start(&home)?);
        let mut new = Self::empty(home, start == 1);
        if start >= 2 {
            new.writes(SPOTS[1].0);
            if start == 2 {
                new.older_copies()?;
            } else {
                Writer::start(&new.home)?.pass(&[])?;
            }
        }
        new.empties_the_log()?;
        if start != 1 {
            new.starts()?;
        }
        Ok(new)
    }

    fn empty(home: Home, is_older: bool) -> Self {
        Self {
            writer: None,
            is_newer: !is_older,
            names: "NotYet",
            repeats: "NotYet",
            unstored: 0,
            asked: None,
            said_clean: false,
            said_forgotten: false,
            search: None,
            home,
        }
    }

    /// Whatever ran before has ended in order.
    fn empties_the_log(&self) -> Result<()> {
        let db = Connection::open(self.home.dir().join("record.db"))?;
        Ok(db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?)
    }

    fn starts(&mut self) -> Result<()> {
        self.is_newer = true;
        self.writer = Some(Writer::start(&self.home)?);
        Ok(())
    }

    fn writes(&mut self, spot: &str) {
        let (_, file) = SPOTS[1];
        if spot == SPOTS[0].0 {
            self.names = "There";
            self.home.write(TRANSCRIPT, Self::text(SPOTS[0].1));
        } else {
            self.repeats = "There";
            self.home.result("clean", file, Self::text(file));
        }
    }

    fn transcript(&self) -> PathBuf {
        self.home.0.join(TRANSCRIPT)
    }

    fn text(source: &str) -> String {
        if source == SPOTS[0].1 {
            named() + "\n"
        } else {
            format!("{VALUE}\n")
        }
    }

    fn writer(&mut self) -> Result<&mut Writer> {
        self.writer.as_mut().ok_or_else(|| "it is not up".into())
    }

    /// This version copies them, and then all is put back as an older one, which
    /// knows no such name, would have stored it. The log stays as after a crash.
    fn older_copies(&mut self) -> Result<()> {
        Writer::start(&self.home)?.pass(&[])?;
        let db = Connection::open(self.home.dir().join("record.db"))?;
        db.pragma_update(None, "secure_delete", true)?;
        db.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
        for source in Disk::look(&self.home)?.sources {
            let name = &source.name;
            db.execute(
                "UPDATE part SET rules=0,data=? WHERE source=(SELECT id FROM source WHERE name=?)",
                params![zstd::encode_all(Self::text(name).as_bytes(), 3)?, name],
            )?;
        }
        Ok(())
    }

    fn unstored(&self) -> Result<usize> {
        let disk = Disk::look(&self.home)?;
        let is_there = [self.names, self.repeats].map(|file| file == "There");
        Ok(SPOTS
            .iter()
            .zip(is_there)
            .filter(|((_, source), is_there)| *is_there && disk.source(source).is_none())
            .count())
    }

    /// The writer has gone on with a command, and may have answered it.
    fn hears(&mut self, at: At) -> Result<()> {
        if at == At::Ended {
            match self.asked.take() {
                Some(Asked::Forget) => self.said_forgotten = true,
                Some(Asked::Redact) => {
                    self.said_clean = Disk::look(&self.home)?.source(SPOTS[0].1).is_some();
                }
                None => return Err("an answer, and nobody has asked".into()),
            }
        }
        Ok(())
    }

    fn asks(&mut self, what: Asked) -> Result<()> {
        self.asked = Some(what);
        let ask = match what {
            Asked::Redact => Ask::Redact,
            Asked::Forget => Ask::Forget(SESSION.into()),
        };
        let at = self.writer()?.until(&ask, &[At::Between])?;
        self.hears(at)
    }

    fn goes_on(&mut self, points: &[At]) -> Result<At> {
        self.writer()?.until(&Ask::Go, points)
    }

    /// Whatever it does next, it finds no space for it.
    fn with_a_full_disk(&mut self, ask: &Ask) -> Result<()> {
        let writer = self.writer()?;
        writer.is(&Ask::DiskIsFull(true))?;
        writer.until(ask, &[])?;
        writer.is(&Ask::DiskIsFull(false))?;
        Ok(())
    }

    /// What it sees is what the database had when it began.
    fn snapshot(search: &Connection) -> Result<Json> {
        let has_session: bool =
            search.query_row("SELECT EXISTS(SELECT 1 FROM session)", [], |r| r.get(0))?;
        let mut has_secret = false;
        let mut parts = search.prepare("SELECT data FROM part")?;
        for data in parts.query_map([], |r| r.get::<_, Vec<u8>>(0))? {
            has_secret |= String::from_utf8(zstd::decode_all(&data?[..])?)?.contains(VALUE);
        }
        Ok(json!({"Some":{"has_secret":has_secret,"has_session":has_session}}))
    }
}

impl Drive for Cleans {
    fn step(&mut self, action: &str, args: Json) -> Result<()> {
        match action {
            "harness_writes" => {
                let [spot]: [String; 1] = from_value(args)?;
                self.writes(&spot);
            }
            "file_goes_away" => {
                self.names = "Gone";
                fs::remove_file(self.transcript())?;
            }
            "record_older_copies" => self.older_copies()?,
            "ends" => {
                self.writer = None;
                self.search = None;
                self.asked = None;
            }
            "record_starts" => self.starts()?,
            "pass_reads" => {
                self.unstored = self.unstored()?;
                self.writer()?.pass(&[At::Gathered])?;
            }
            "record_cleans_first" => {
                self.goes_on(&[At::Rewritten])?;
            }
            // Only one that goes part by part stops here once more.
            "redact_goes_on" => match self.asked {
                Some(_) => {
                    let at = self.goes_on(&[At::Between])?;
                    self.hears(at)?;
                }
                None => {
                    self.goes_on(&[At::Rewritten])?;
                }
            },
            "copy_goes_on" => {
                self.goes_on(&[At::Cleaned])?;
            }
            "record_stores_one" => {
                let at = self.goes_on(&[At::Stored])?;
                self.unstored = self.unstored.saturating_sub(1);
                if self.unstored == 0 && at != At::Ended {
                    self.goes_on(&[])?;
                }
            }
            "record_is_broken_off" | "record_ends_before_the_log_is_empty" => {
                self.writer()?.give_way()?;
            }
            "record_finds_no_space" => self.with_a_full_disk(&Ask::Go)?,
            "record_redact_fails" => self.with_a_full_disk(&Ask::Redact)?,
            "record_redacts" => self.asks(Asked::Redact)?,
            "person_forgets" => self.asks(Asked::Forget)?,
            "record_answers" => {
                // After a crash nobody waits for the answer, so they ask again.
                if self.asked.is_none() {
                    self.asks(Asked::Forget)?;
                }
                let at = self.goes_on(&[At::Between])?;
                self.hears(at)?;
            }
            "search_begins" => {
                let search = Connection::open_with_flags(
                    self.home.dir().join("record.db"),
                    OpenFlags::SQLITE_OPEN_READ_ONLY,
                )?;
                search.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
                search.execute_batch("BEGIN")?;
                Self::snapshot(&search)?;
                self.search = Some(search);
            }
            "search_ends" => self.search = None,
            _ => return unknown(action),
        }
        Ok(())
    }

    fn state(&mut self) -> Result<Json> {
        let disk = Disk::look(&self.home)?;
        let has_row = disk.has_session(SESSION)?;
        let mut record = Vec::new();
        let mut state = json!({
            "is_newer": self.is_newer,
            "files": pairs([("NamesIt", self.names), ("RepeatsIt", self.repeats)]),
            "has_row": has_row,
            "index": pairs([("NamesIt", "None"), ("RepeatsIt", "None")]),
            "has_tombstone": disk.has_tombstone(SESSION)?,
            "search": match &self.search {
                Some(search) => Self::snapshot(search)?,
                None => json!("None"),
            },
            "is_between": self.search.as_ref().is_some_and(Connection::is_autocommit),
            "said_clean": self.said_clean,
            "said_forgotten": self.said_forgotten,
        });
        let mut shows_it = false;
        for (spot, name) in SPOTS {
            let text = match disk.source(name) {
                None => json!("None"),
                Some(source) => {
                    let is_new = source.rules.iter().all(|rules| *rules == RULES);
                    state[format!("by_newer[{spot}]")] = is_new.into();
                    let shown = source.text.contains(VALUE);
                    shows_it |= shown;
                    json!({"Some": if shown {
                        "WithSecret"
                    } else if source.text.contains("[REDACTED:") {
                        "Redacted"
                    } else {
                        &source.text
                    }})
                }
            };
            record.push((spot, text));
        }
        state["record"] = pairs(record);
        // An older version is only played, and leaves no log.
        if !self.is_newer {
            return Ok(state);
        }
        state["up"] = self.writer.is_some().into();
        state["log_is_empty"] = disk.log_is_empty.into();
        // What is still in the record leaves no other trace that can be told
        // from it. And new lines may be written over a trace in the log.
        for (trace, is_stored, text) in [
            ("OfTheSecret", shows_it, VALUE),
            ("OfTheSession", has_row, SESSION),
        ] {
            let is_found = disk.has(text);
            if !is_stored && (is_found || disk.log_is_empty) {
                state[format!("traces[{trace}]")] = is_found.into();
            }
        }
        let is_in_a_pass = self.asked.is_none()
            && self
                .writer
                .as_ref()
                .is_some_and(|writer| writer.at != At::Ended);
        if !is_in_a_pass {
            state["knows"] = match &mut self.writer {
                Some(writer) => writer.is(&Ask::Knows {
                    session: SESSION.into(),
                    text: VALUE.into(),
                })?,
                None => false,
            }
            .into();
            if self.asked != Some(Asked::Redact) {
                state["job"] = "Rests".into();
            }
        }
        Ok(state)
    }

    fn history(&self) -> Json {
        json!({
            "is_cut_off":false,"up":true,"knows":false,"log_is_empty":true,"job":"Rests",
            "traces":pairs([("OfTheSecret",false),("OfTheSession",false)]),
        })
    }
}
