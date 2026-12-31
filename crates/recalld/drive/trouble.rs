use crate::{
    Drive,
    disk::{Disk, pairs},
    support::{Home, append},
    unknown,
    writer::{Ask, At, Writer},
};
use recalld::Result;
use serde_json::{Value as Json, from_value, json};
use std::{
    fs::{self, File, Permissions},
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    time::SystemTime,
};

const ALL: [&str; 3] = ["One", "Two", "Three"];

/// Three sessions of Codex, with one file each. One that is broken is a new
/// file, and it may not be read.
pub struct Trouble {
    writer: Writer,
    home: Home,
}

impl Trouble {
    pub fn new() -> Result<Self> {
        let home = Home::new();
        Ok(Self {
            writer: Writer::start(&home)?,
            home,
        })
    }

    fn path(&self, which: &str) -> PathBuf {
        self.home.0.join(format!(".codex/sessions/{which}.jsonl"))
    }

    fn breaks(&self, which: &str, is_broken: bool) -> Result<()> {
        let path = self.path(which);
        fs::set_permissions(&path, Permissions::from_mode(0o600))?;
        File::open(&path)?.set_modified(SystemTime::now())?;
        if is_broken {
            fs::set_permissions(&path, Permissions::from_mode(0o000))?;
        }
        Ok(())
    }

    fn file(&self, which: &str) -> Result<Json> {
        let path = self.path(which);
        if !path.try_exists()? {
            return Ok(json!("None"));
        }
        let meta = path.metadata()?;
        let is_broken = meta.permissions().mode() & 0o777 == 0;
        // Its lines after the first one have the same length.
        let first = crate::support::meta(which, None).len() as u64 + 1;
        Ok(json!({"Some":{"lines":(meta.len() - first) / 5,"is_broken":is_broken}}))
    }
}

impl Drive for Trouble {
    fn step(&mut self, action: &str, args: Json) -> Result<()> {
        let which = || -> Result<String> {
            let [which]: [String; 1] = from_value(args)?;
            Ok(which)
        };
        match action {
            "harness_begins" => {
                let which = which()?;
                self.home.codex(&which, &which, "line\n");
            }
            "harness_writes" => append(&self.path(&which()?), "line\n"),
            "file_breaks" => self.breaks(&which()?, true)?,
            "file_is_mended" => self.breaks(&which()?, false)?,
            "file_goes_away" => fs::remove_file(self.path(&which()?))?,
            "pass_lists" => {
                self.writer.pass(&[At::Listed])?;
            }
            "pass_ends" => {
                self.writer.until(&Ask::Go, &[])?;
            }
            _ => return unknown(action),
        }
        Ok(())
    }

    fn state(&mut self) -> Result<Json> {
        let disk = Disk::look(&self.home)?;
        let (mut files, mut record) = (vec![], vec![]);
        for which in ALL {
            files.push((which, self.file(which)?));
            let lines = disk.lines_of(&format!("codex-{which}"))?;
            record.push((which, lines.unwrap_or(1).saturating_sub(1)));
        }
        let mut state = json!({"files": pairs(files), "record": pairs(record)});
        // During a pass it says nothing of the last one any more.
        if self.writer.at == At::Ended {
            state["listed"] = "None".into();
            state["has_said"] = self.writer.is(&Ask::HasSaidAnError)?.into();
        }
        Ok(state)
    }

    fn history(&self) -> Json {
        json!({"is_new":pairs(ALL.map(|w| (w, false))),"held_up":[],"left_behind":[]})
    }
}
