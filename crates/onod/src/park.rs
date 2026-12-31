//! What the files say against closing a worker's tab (RFD 0014, section 4). Claude Code
//! documents none of them. So one that is there and cannot be read is a reason, like
//! everything else that is not known.
use crate::{
    delivery::{CleanStop, FileId, Part, Session},
    history::open_file,
};
use ono_harnesses::history::tab::OwnLines;
use serde::{Deserialize, de::IgnoredAny};
use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};

/// From here on a resume can ask a question before it goes on.
const LARGE: u64 = 300_000;
/// More than any list of schedules has.
const MOST_SCHEDULES: u64 = 16 * 1024 * 1024;

/// A transcript, and where in it the tab's own lines begin.
#[derive(Debug, Clone)]
struct Own {
    file: FileId,
    begin: u64,
    lines: OwnLines,
}

/// How far the tab's transcripts have been read. Between two looks only what is new is read,
/// so the first time can be without the engine's lock.
#[derive(Debug, Clone, Default)]
pub struct Reading {
    files: Vec<Own>,
}

impl Reading {
    /// Reads all that the tab has written, up to now.
    pub fn read_on(&mut self, parts: &[Part]) -> Result<(), String> {
        let read = self.read_each(parts);
        if read.is_err() {
            // Whatever it had is not to be taken for the whole.
            self.files.clear();
        }
        read.map_err(|e| format!("a transcript of the tab cannot be read: {e}"))
    }

    fn read_each(&mut self, parts: &[Part]) -> io::Result<()> {
        for part in parts {
            let Some((id, file)) = open(part, parts)? else {
                continue;
            };
            // A tab can come back to a file. What is between two parts is no other's then,
            // as after a change of the folder, or it is one more reason.
            let same = parts.iter().filter(|other| other.file == Some(id));
            let begin = same.map(|other| other.begin).min().unwrap_or(part.begin);
            let known = self.files.iter_mut().find(|own| own.file == id);
            match known {
                Some(own) if own.begin == begin => own.lines.read_on(&file)?,
                known => {
                    let mut lines = OwnLines::from(&file, begin)?;
                    lines.read_on(&file)?;
                    let own = Own {
                        file: id,
                        begin,
                        lines,
                    };
                    match known {
                        Some(known) => *known = own,
                        None => self.files.push(own),
                    }
                }
            }
        }
        Ok(())
    }

    fn of(&self, part: &Part) -> Option<&OwnLines> {
        let own = self.files.iter().find(|own| Some(own.file) == part.file);
        own.map(|own| &own.lines)
    }

    /// Whether the agent has written nothing since this `Stop`, as far as its transcripts
    /// say. One in which no reply is found before it is not written as onod thinks.
    fn is_the_last(&self, stop: &CleanStop, parts: &[Part]) -> bool {
        let Some((part, lines)) = parts
            .get(stop.part)
            .and_then(|part| Some((part, self.of(part)?)))
        else {
            return false;
        };
        let mut later = parts
            .iter()
            .skip(stop.part + 1)
            .filter(|later| later.file != part.file);
        lines.replied_by(stop.place)
            && !lines.replied_after(stop.place)
            && !later.any(|later| {
                let lines = self.of(later);
                // None if there is no file yet.
                lines.is_some_and(|lines| lines.replied_after(later.begin))
            })
    }

    /// Why closing the tab would lose something, or make its resume ask a question. Call
    /// after `read_on`.
    pub fn speaks_against(&self, session: &Session) -> Option<String> {
        let Some(conversation) = session.conversation() else {
            return Some("it has no conversation to resume".into());
        };
        let Some(transcript) = conversation.transcript.as_deref() else {
            return Some("its transcript is not known".into());
        };
        let parts = session.parts();
        let stop = session
            .clean_stop()
            .filter(|stop| stop.conversation == conversation.id && self.is_the_last(stop, parts));
        let Some(stop) = stop else {
            return Some(
                "a wakeup or a cron can be set: no stop of its last turn says that none is".into(),
            );
        };
        let chosen = self.files.iter().find_map(|own| own.lines.choice());
        if let Some(choice) = chosen {
            return Some(format!("{choice}, which a resume would lose"));
        }
        let context = parts
            .get(stop.part)
            .and_then(|part| self.of(part)?.context());
        match context {
            None => return Some("the size of its conversation is not known".into()),
            Some(size) if size >= LARGE => {
                return Some(format!(
                    "its conversation has {size} tokens, and a resume could ask about that"
                ));
            }
            Some(_) => {}
        }
        summary(transcript).or_else(|| {
            let cwd = session.place().map(|place| place.cwd.as_path());
            cwd.map_or_else(|| Some("it has no tab".into()), schedules)
        })
    }
}

/// The file of a part, wherever it is by now: `EnterWorktree` moves it to another folder.
/// None if nothing has been written yet.
fn open(part: &Part, parts: &[Part]) -> io::Result<Option<(FileId, File)>> {
    let Some(id) = part.file else {
        // If there is one by now, onod has not heard of what is in it.
        return match part.path.try_exists()? {
            true => Err(io::Error::other("it was written without a hook")),
            false => Ok(None),
        };
    };
    let same = parts.iter().rev().filter(|other| other.file == Some(id));
    for path in same.map(|other| &other.path) {
        match open_file(path) {
            Ok(file) if FileId::from(&file.metadata()?) == id => return Ok(Some((id, file))),
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            Ok(_) | Err(_) => {}
        }
    }
    Err(io::Error::new(io::ErrorKind::NotFound, "it is gone"))
}

/// Claude Code's summary in advance, in a folder that is called as the transcript is. With
/// one a resume asks whether to go on from it.
fn summary(transcript: &Path) -> Option<String> {
    let file = transcript.with_extension("").join("precompact.json");
    match file.try_exists() {
        Ok(false) => None,
        Ok(true) => Some(
            "Claude Code has made a summary in advance, and a resume could ask about that".into(),
        ),
        Err(e) => Some(format!("{} cannot be looked for: {e}", file.display())),
    }
}

#[derive(Deserialize)]
struct Schedules {
    tasks: Vec<IgnoredAny>,
}

/// The durable crons of a folder, which no hook lists.
fn schedules(cwd: &Path) -> Option<String> {
    let path = cwd.join(".claude/scheduled_tasks.json");
    let read = |mut file: File| {
        let mut text = Vec::new();
        file.by_ref().take(MOST_SCHEDULES).read_to_end(&mut text)?;
        Ok(serde_json::from_slice::<Schedules>(&text)?)
    };
    match open_file(&path).and_then(read) {
        Ok(found) if found.tasks.is_empty() => None,
        Ok(_) => Some(format!("a durable cron is set in {}", path.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => Some(format!("{} cannot be read: {e}", path.display())),
    }
}
