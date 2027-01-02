use crate::{
    Drive,
    disk::Disk,
    support::{Home, meta},
    unknown,
    writer::{Ask, At, Writer},
};
use recalld::Result;
use serde_json::{Value as Json, from_value, json};
use std::{fs, path::PathBuf};

const TREE: [(&str, &str, Option<&str>); 3] = [
    ("First", "root", None),
    ("Subagent", "child", Some("root")),
    ("Its", "leaf", Some("child")),
];

/// The one that began last has the newest file, so a pass lists it first.
pub struct Family {
    writer: Option<Writer>,
    begun: Vec<String>,
    /// The person has not been answered yet.
    forgets: bool,
    home: Home,
}

impl Family {
    pub fn new() -> Result<Self> {
        let home = Home::new();
        let mut family = Self {
            writer: Some(Writer::start(&home)?),
            begun: vec![],
            forgets: false,
            home,
        };
        family.begins("First")?;
        Ok(family)
    }

    fn path(&self, id: &str) -> PathBuf {
        self.home.0.join(format!(".codex/sessions/{id}.jsonl"))
    }

    fn begins(&mut self, member: &str) -> Result<()> {
        let (_, id, parent) = find(member)?;
        self.home.write(
            &format!(".codex/sessions/{id}.jsonl"),
            meta(id, parent) + "\n",
        );
        self.begun.push(member.into());
        Ok(())
    }

    fn writer(&mut self) -> Result<&mut Writer> {
        self.writer.as_mut().ok_or_else(|| "it is not up".into())
    }
}

fn find(member: &str) -> Result<(&'static str, &'static str, Option<&'static str>)> {
    TREE.into_iter()
        .find(|(name, _, _)| *name == member)
        .ok_or_else(|| "no such member".into())
}

impl Drive for Family {
    fn step(&mut self, action: &str, args: Json) -> Result<()> {
        const DONE: [At; 2] = [At::Stored, At::Forgotten];
        match action {
            "begins" => {
                let [member]: [String; 1] = from_value(args)?;
                self.begins(&member)?;
            }
            "file_goes_away" => {
                let [member]: [String; 1] = from_value(args)?;
                fs::remove_file(self.path(find(&member)?.1))?;
            }
            // It goes on with the pass that is on. That one may have been
            // through already, and then the next one has to find something.
            "record_sees_one" => {
                let writer = self.writer()?;
                if writer.at == At::Ended || writer.until(&Ask::Go, &DONE)? == At::Ended {
                    writer.pass(&DONE)?;
                }
            }
            "record_sees_nothing_new" => {
                let writer = self.writer()?;
                if writer.at != At::Ended {
                    writer.until(&Ask::Go, &[])?;
                }
                writer.pass(&[])?;
            }
            "person_forgets" => {
                let writer = self.writer()?;
                writer.give_way()?;
                writer.until(&Ask::Forget("codex-root".into()), &[At::Between])?;
                self.forgets = true;
            }
            "removes" => {
                self.writer()?.until(&Ask::Go, &[])?;
                self.forgets = false;
            }
            "record_starts_and_removes" => {
                self.writer = None;
                self.writer = Some(Writer::start(&self.home)?);
                self.forgets = false;
            }
            _ => return unknown(action),
        }
        Ok(())
    }

    fn state(&mut self) -> Result<Json> {
        let disk = Disk::look(&self.home)?;
        let (mut files, mut record, mut tombstones) = (vec![], vec![], vec![]);
        for (member, id, _) in TREE {
            let session = format!("codex-{id}");
            if self.path(id).try_exists()? {
                files.push(member);
            }
            if disk.has_session(&session)? {
                record.push(member);
            }
            if disk.has_tombstone(&session)? {
                tombstones.push(member);
            }
        }
        let is_asked = tombstones.contains(&"First");
        Ok(json!({
            "begun": self.begun, "files": files, "record": record, "tombstones": tombstones,
            "is_asked": is_asked, "is_done": is_asked && !self.forgets,
        }))
    }

    fn history(&self) -> Json {
        // A run starts before the writer has listed any files.
        json!({"is_cut_off": false, "listed": []})
    }
}
