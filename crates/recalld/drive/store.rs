use crate::{
    Drive,
    disk::{Disk, pairs},
    support::{Home, append},
    unknown,
    writer::{Ask, At, Writer},
};
use recalld::Result;
use serde_json::{Value as Json, json};
use std::{fs, path::PathBuf};

const SESSION: &str = "codex-store";

/// One transcript of Codex. Each has a first line that says whose it is, which
/// is none of the model's lines.
pub struct Store {
    writer: Option<Writer>,
    /// Only if the lock does not keep it out.
    second: Option<Writer>,
    /// Two of them have a memory each, and the model has one.
    had_two: bool,
    /// The person has not been answered yet.
    forgets: bool,
    written: usize,
    rewrites: usize,
    home: Home,
}

impl Store {
    /// The file can be some days old already, with two lines.
    pub fn new(is_old: bool) -> Result<Self> {
        let home = Home::new();
        home.codex("store", "store", if is_old { "1\n2\n" } else { "" });
        Ok(Self {
            writer: Some(Writer::start(&home)?),
            second: None,
            had_two: false,
            forgets: false,
            written: if is_old { 2 } else { 0 },
            rewrites: 0,
            home,
        })
    }

    fn path(&self, is_packed: bool) -> PathBuf {
        let end = if is_packed { ".zst" } else { "" };
        self.home
            .0
            .join(format!(".codex/sessions/store.jsonl{end}"))
    }

    /// The file as it is, and whether it is compressed.
    fn file(&self) -> Result<Option<(String, bool)>> {
        for is_packed in [false, true] {
            let path = self.path(is_packed);
            if path.try_exists()? {
                let data = fs::read(path)?;
                let data = if is_packed {
                    zstd::decode_all(&data[..])?
                } else {
                    data
                };
                return Ok(Some((String::from_utf8(data)?, is_packed)));
            }
        }
        Ok(None)
    }

    /// Another file, at this path or at the other one.
    fn replace(&self, text: &str, is_packed: bool) -> Result<()> {
        let data = if is_packed {
            zstd::encode_all(text.as_bytes(), 3)?
        } else {
            text.into()
        };
        let new = self.home.0.join("new");
        fs::write(&new, data)?;
        self.remove()?;
        Ok(fs::rename(new, self.path(is_packed))?)
    }

    fn remove(&self) -> Result<()> {
        for is_packed in [false, true] {
            let path = self.path(is_packed);
            if path.try_exists()? {
                fs::remove_file(path)?;
            }
        }
        Ok(())
    }

    fn there(&self) -> Result<(String, bool)> {
        self.file()?.ok_or_else(|| "there is no file".into())
    }

    fn writer(&mut self) -> Result<&mut Writer> {
        self.writer.as_mut().ok_or_else(|| "it is not up".into())
    }

    /// Whoever has the command.
    fn forgetting(&mut self) -> Result<&mut Writer> {
        let by_the_second = self.second.is_some();
        if by_the_second {
            &mut self.second
        } else {
            &mut self.writer
        }
        .as_mut()
        .ok_or_else(|| "it is not up".into())
    }

    fn numbers(text: &str) -> Result<Vec<usize>> {
        Ok(text
            .lines()
            .filter(|line| !line.starts_with('{'))
            .map(str::parse)
            .collect::<std::result::Result<_, _>>()?)
    }
}

impl Drive for Store {
    fn step(&mut self, action: &str, _: Json) -> Result<()> {
        match action {
            "harness_writes" => {
                self.written += 1;
                let line = format!("{}\n", self.written);
                match self.there()? {
                    (text, true) => self.replace(&(text + &line), false)?,
                    (_, false) => append(&self.path(false), line),
                }
            }
            // Minutes and days are not waited for.
            "time_passes" => {}
            "harness_cleans_up" | "person_deletes" => self.remove()?,
            "harness_compresses" => {
                self.rewrites += 1;
                self.replace(&self.there()?.0, true)?;
            }
            "record_is_written_anew" => {
                self.rewrites += 1;
                let (text, _) = self.there()?;
                let left: String = text
                    .split_inclusive('\n')
                    .enumerate()
                    .filter(|(n, _)| *n != 1)
                    .map(|(_, line)| line)
                    .collect();
                self.replace(&left, false)?;
            }
            "crashes" => {
                self.writer = None;
                self.second = None;
                self.forgets = false;
            }
            "record_starts" => self.writer = Some(Writer::start(&self.home)?),
            "record_looks" | "record_passes_by" => {
                self.writer()?.pass(&[])?;
            }
            "record_reads" => {
                self.writer()?.pass(&[At::Gathered])?;
            }
            "a_pass_gives_way" => self.writer()?.give_way()?,
            "stores_them" => {
                self.writer()?.until(&Ask::Go, &[At::Stored])?;
                let disk = Disk::look(&self.home)?;
                let is_whole = disk
                    .sources
                    .iter()
                    .all(|s| s.lines == s.text.lines().count());
                if is_whole && self.writer()?.at != At::Ended {
                    self.writer()?.until(&Ask::Go, &[])?;
                }
            }
            "stores_the_position" => {
                self.writer()?.until(&Ask::Go, &[])?;
            }
            "person_forgets" => {
                if self.writer()?.at != At::Ended {
                    self.second = Some(Writer::start(&self.home)?);
                    self.had_two = true;
                }
                self.forgets = true;
                self.forgetting()?
                    .until(&Ask::Forget(SESSION.into()), &[At::Between])?;
            }
            "record_removes" => {
                self.forgetting()?.until(&Ask::Go, &[])?;
                self.second = None;
                self.forgets = false;
            }
            _ => return unknown(action),
        }
        Ok(())
    }

    fn state(&mut self) -> Result<Json> {
        let disk = Disk::look(&self.home)?;
        let file = self.file()?;
        let mut record = [vec![], vec![]];
        let mut newest = None;
        for source in &disk.sources {
            let n: usize = source.name.parse()?;
            *record.get_mut(n).ok_or("a third source")? = Self::numbers(&source.text)?;
            newest = newest.max(Some((n, source.lines.saturating_sub(1))));
        }
        let mut state = json!({
            "file": match &file {
                Some((text, _)) => json!({"Some": Self::numbers(text)?}),
                None => json!("None"),
            },
            "is_packed": matches!(file, Some((_, true))),
            "next_line": self.written + 1,
            "rewrites": self.rewrites,
            "record": pairs(record.into_iter().enumerate()),
            "position": newest.map_or(0, |(_, position)| position),
            "index": [], "indexed": pairs([(0, 0), (1, 0)]), "beside": "None",
            "up": self.writer.is_some(),
        });
        if let Some((n, _)) = newest {
            state["generation"] = n.into();
        }
        let has_tombstone = disk.has_tombstone(SESSION)?;
        let is_there = disk.has_session(SESSION)?;
        // Once it has answered, or has started again, it is done with it, also
        // if something is there again. If it is down, a row says that it is not.
        let is_done = has_tombstone && !self.forgets && self.writer.is_some();
        if !has_tombstone && !self.forgets {
            state["forgetting"] = "Nobody".into();
        } else if is_done {
            state["forgetting"] = "Done".into();
        } else if self.forgets || is_there {
            state["forgetting"] = "Asked".into();
        }
        let path = self.path(state["is_packed"] == true);
        let forgets = self.forgets;
        let is_reading = match &mut self.writer {
            Some(writer) => writer.at != At::Ended && (!forgets || self.second.is_some()),
            None => false,
        };
        if !is_reading {
            state["taken"] = "None".into();
            state["unnoted"] = "None".into();
            if !self.had_two {
                state["known"] = match &mut self.writer {
                    Some(writer) => writer.is(&Ask::Follows(path))?,
                    None => false,
                }
                .into();
            }
        }
        Ok(state)
    }

    fn history(&self) -> Json {
        json!({"age":if self.written == 0 { 0 } else { 2 },"begins_anew":false,"had_time":false,"lost":false,"excused":false,"generation":0})
    }
}
