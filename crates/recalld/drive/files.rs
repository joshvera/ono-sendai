use crate::{
    Drive,
    disk::{Disk, pairs},
    support::{Home, append, meta},
    unknown,
    writer::Writer,
};
use recalld::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, from_value, json};
use std::fs;

#[derive(Clone, Copy, Serialize, Deserialize)]
struct Numbered {
    file: usize,
    number: usize,
}

const COPY: &str = ".codex/archived_sessions/copy.jsonl";

/// They stay where they are, through all passes and restarts.
pub struct Files {
    writer: Option<Writer>,
    rewrites: usize,
    home: Home,
}

fn name(file: usize) -> String {
    format!(".codex/sessions/file{file}.jsonl")
}

fn numbered(text: &str) -> Result<Vec<Numbered>> {
    // The first line says whose the file is.
    Ok(text
        .lines()
        .skip(1)
        .map(serde_json::from_str)
        .collect::<serde_json::Result<_>>()?)
}

impl Files {
    pub fn new() -> Result<Self> {
        let home = Home::new();
        let files = Self {
            writer: Some(Writer::start(&home)?),
            rewrites: 0,
            home,
        };
        files.write(1, 1)?;
        Ok(files)
    }

    fn write(&self, file: usize, number: usize) -> Result<()> {
        let path = self.home.0.join(name(file));
        if !path.try_exists()? {
            self.home.write(&name(file), meta("files", None) + "\n");
        }
        let line = serde_json::to_string(&Numbered { file, number })?;
        append(&path, line + "\n");
        Ok(())
    }

    fn read(&self, path: &str) -> Result<Vec<Numbered>> {
        let path = self.home.0.join(path);
        if path.try_exists()? {
            numbered(&fs::read_to_string(path)?)
        } else {
            Ok(vec![])
        }
    }

    fn pass(&mut self) -> Result<()> {
        self.writer.as_mut().ok_or("it is not up")?.pass(&[])?;
        Ok(())
    }
}

impl Drive for Files {
    fn step(&mut self, action: &str, args: Json) -> Result<()> {
        match action {
            "harness_writes" => {
                let [file]: [usize; 1] = from_value(args)?;
                let last = *self.read(&name(file))?.last().ok_or("no such file")?;
                self.write(file, last.number + 1)?;
            }
            "person_goes_back" => {
                let [file, to]: [usize; 2] = from_value(args)?;
                self.write(file + 1, to)?;
            }
            "harness_leaves_a_copy" => {
                let [file]: [usize; 1] = from_value(args)?;
                let text = fs::read(self.home.0.join(name(file)))?;
                self.home.write(COPY, text);
            }
            "harness_writes_it_anew" => {
                let [file]: [usize; 1] = from_value(args)?;
                let path = self.home.0.join(name(file));
                let text: String = fs::read_to_string(&path)?
                    .split_inclusive('\n')
                    .enumerate()
                    .filter(|(n, _)| *n != 2)
                    .map(|(_, line)| line)
                    .collect();
                let new = self.home.write("new", text);
                fs::rename(new, path)?;
                self.rewrites += 1;
            }
            "record_pass" => self.pass()?,
            "record_pass_after_a_start" => {
                self.writer = None;
                self.writer = Some(Writer::start(&self.home)?);
                self.pass()?;
            }
            _ => return unknown(action),
        }
        Ok(())
    }

    fn state(&mut self) -> Result<Json> {
        let mut record: [Vec<Numbered>; 5] = Default::default();
        for source in &Disk::look(&self.home)?.sources {
            let n: usize = source.name.parse()?;
            *record.get_mut(n).ok_or("a source too many")? = numbered(&source.text)?;
        }
        let mut files = Vec::new();
        for file in 1..=3 {
            files.push((file, json!(self.read(&name(file))?)));
        }
        Ok(json!({
            "files": pairs(files), "copy": self.read(COPY)?, "rewrites": self.rewrites,
            "record": pairs((1..).zip(record.iter().map(|lines| json!(lines)))),
            "indexed": pairs((1..=5).map(|s| (s, 0))), "marked": [],
        }))
    }

    fn history(&self) -> Json {
        json!({"written":[{"file":1,"number":1}],"given_up":[]})
    }
}
