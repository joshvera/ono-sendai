use crate::{
    Drive,
    disk::{Disk, pairs},
    support::{Home, VALUE, append, meta, named},
    unknown,
    writer::{Ask, At, Writer},
};
use recalld::Result;
use serde_json::{Value as Json, from_value, json};
use std::{
    fs::{self, Permissions},
    os::unix::fs::PermissionsExt,
    path::PathBuf,
};

const SESSION: &str = "codex-names";
const NAMING: [(&str, &str); 2] = [
    ("Former", ".codex/sessions/former.jsonl"),
    ("Latter", ".codex/archived_sessions/latter.jsonl"),
];
const REPEATS: &str = ".codex/sessions/repeats.jsonl";

/// Three files of one session. One that is absent is kept elsewhere, so it is
/// the same one when it comes back.
pub struct Names {
    writer: Option<Writer>,
    repeats: usize,
    home: Home,
}

impl Names {
    pub fn new() -> Result<Self> {
        let home = Home::new();
        let names = Self {
            writer: Some(Writer::start(&home)?),
            repeats: 0,
            home,
        };
        fs::create_dir_all(names.home.0.join(".codex/sessions"))?;
        fs::create_dir_all(names.home.0.join(".codex/archived_sessions"))?;
        for (naming, _) in NAMING {
            let text = format!("{}\n{}\n", meta("names", None), named());
            fs::write(names.elsewhere(naming), text)?;
        }
        names.change("Former", "Open")?;
        Ok(names)
    }

    fn elsewhere(&self, naming: &str) -> PathBuf {
        self.home.0.join(naming)
    }

    fn path(&self, naming: &str) -> Result<PathBuf> {
        let (_, path) = NAMING
            .into_iter()
            .find(|(name, _)| *name == naming)
            .ok_or("no such file")?;
        Ok(self.home.0.join(path))
    }

    fn change(&self, naming: &str, to: &str) -> Result<()> {
        let (path, elsewhere) = (self.path(naming)?, self.elsewhere(naming));
        let mode = |mode| fs::set_permissions(&path, Permissions::from_mode(mode));
        if to == "Absent" {
            return Ok(fs::rename(&path, elsewhere)?);
        }
        if elsewhere.try_exists()? {
            fs::rename(elsewhere, &path)?;
        }
        match to {
            "Open" => mode(0o600)?,
            "Shut" => mode(0o000)?,
            _ => return Err("no such state".into()),
        }
        Ok(())
    }

    fn writer(&mut self) -> Result<&mut Writer> {
        self.writer.as_mut().ok_or_else(|| "it is not up".into())
    }
}

impl Drive for Names {
    fn step(&mut self, action: &str, args: Json) -> Result<()> {
        match action {
            "harness_repeats_it" => {
                self.repeats += 1;
                let path = self.home.0.join(REPEATS);
                if !path.try_exists()? {
                    self.home.write(REPEATS, meta("names", None) + "\n");
                }
                append(&path, format!("{VALUE}\n"));
            }
            "file_changes" => {
                let [naming, to]: [String; 2] = from_value(args)?;
                self.change(&naming, &to)?;
            }
            "pass" => {
                self.writer()?.pass(&[])?;
            }
            "pass_is_broken_off" => {
                self.writer()?.pass(&[At::Gathered])?;
                self.writer()?.give_way()?;
            }
            "starts_again" => {
                self.writer = None;
                self.writer = Some(Writer::start(&self.home)?);
            }
            _ => return unknown(action),
        }
        Ok(())
    }

    fn state(&mut self) -> Result<Json> {
        let disk = Disk::look(&self.home)?;
        let (mut files, mut passes_over) = (vec![], vec![]);
        let mut at = json!("None");
        let mut needs_read = false;
        for (naming, _) in NAMING {
            let path = self.path(naming)?;
            files.push((
                naming,
                match path.symlink_metadata() {
                    Err(_) => "Absent",
                    Ok(meta) if meta.permissions().mode() & 0o777 == 0 => "Shut",
                    Ok(_) => "Open",
                },
            ));
            if let Some(source) = disk.sources.iter().find(|source| source.path == path) {
                at = json!({"Some":naming});
                // This drive only renames a file or changes its permissions.
                // A different timestamp on disk must come from the writer.
                let live = if path.try_exists()? {
                    path.clone()
                } else {
                    self.elsewhere(naming)
                };
                use std::os::unix::fs::MetadataExt;
                let info = live.symlink_metadata()?;
                needs_read = source.mtime != info.mtime() * 1_000_000_000 + info.mtime_nsec();
            }
            if self.writer()?.is(&Ask::PassesOver(path))? {
                passes_over.push(naming);
            }
        }
        let repeats = self.home.0.join(REPEATS);
        let stored: Vec<_> = disk
            .sources
            .iter()
            .filter(|source| source.path == repeats)
            .flat_map(|source| source.text.lines().skip(1))
            .map(|line| match line {
                VALUE => "WithSecret",
                line if line.contains("[REDACTED:") => "Redacted",
                line => line,
            })
            .collect();
        let knows = self.writer()?.is(&Ask::Knows {
            session: SESSION.into(),
            text: VALUE.into(),
        })?;
        Ok(json!({
            "files": pairs(files), "repeats": self.repeats, "path": at, "stored": stored,
            "knows": knows, "passes_over": passes_over, "needs_read":needs_read,
        }))
    }

    fn history(&self) -> Json {
        json!({"is_missed":false})
    }
}
