//! One commit after the other, and the bytes behind each.

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout};

use crate::git::command::{Git, code, message};
use crate::names::hex;

const RECORD: &str = "record.json";
const OPERATION: &str = "operation.json";
/// Author, committer and an empty message.
const REST_OF_A_COMMIT: &str =
    "author ono-handoff <> 0 +0000\ncommitter ono-handoff <> 0 +0000\n\n";

/// Git's name of an object, as a text.
pub(super) type Id = String;

/// One revision as it is stored, and not looked at yet.
pub(super) struct Raw {
    pub commit: Id,
    parent: Option<Id>,
    tree: Id,
    operation_id: Id,
    record_id: Id,
    pub operation: Vec<u8>,
    pub record: Vec<u8>,
}

impl Raw {
    pub fn ids(&self) -> [&Id; 4] {
        [
            &self.commit,
            &self.tree,
            &self.operation_id,
            &self.record_id,
        ]
    }
}

pub(super) enum Failure {
    /// Of this very object.
    Corrupt(String),
    /// Git did not get as far as to say anything of it.
    Unavailable(String),
}

/// What could be read, from the tip on, and what was in the way of the rest.
pub(super) struct Chain {
    pub newest_first: Vec<Raw>,
    pub broken_by: Option<Failure>,
}

/// Follows the parents that the commits themselves name. Nothing that Git keeps beside them, such as a shallow boundary, counts.
pub(super) fn chain(git: &Git, tip: Id) -> Chain {
    let mut newest_first = Vec::new();
    let broken_by = follow(git, tip, &mut newest_first).err();
    Chain {
        newest_first,
        broken_by,
    }
}

fn follow(git: &Git, tip: Id, newest_first: &mut Vec<Raw>) -> Result<(), Failure> {
    let mut reader = Reader::start(git).map_err(Failure::Unavailable)?;
    // Real hashes make no circle, but these are not checked yet.
    let mut seen = BTreeSet::new();
    let mut next = Some(tip);
    while let Some(commit) = next {
        if !seen.insert(commit.clone()) {
            return Err(Failure::Corrupt(format!("{commit} comes before itself")));
        }
        let raw = revision(&mut reader, commit)?;
        next = raw.parent.clone();
        newest_first.push(raw);
    }
    Ok(())
}

fn revision(reader: &mut Reader, commit: Id) -> Result<Raw, Failure> {
    let foreign = |what: &str, id: &str| Failure::Corrupt(format!("{id} is no {what} of a store"));
    let bytes = reader.read("commit", &commit)?;
    let (tree, parent) = parse_commit(&bytes).ok_or_else(|| foreign("commit", &commit))?;
    let bytes = reader.read("tree", &tree)?;
    let (operation_id, record_id) =
        parse_tree(&bytes, commit.len() / 2).ok_or_else(|| foreign("tree", &tree))?;
    let operation = reader.read("blob", &operation_id)?;
    let record = reader.read("blob", &record_id)?;
    Ok(Raw {
        commit,
        parent,
        tree,
        operation_id,
        record_id,
        operation,
        record,
    })
}

fn is_id(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(super) fn commit(tree: &str, parent: Option<&str>) -> Vec<u8> {
    let parent = parent.map_or(String::new(), |id| format!("parent {id}\n"));
    format!("tree {tree}\n{parent}{REST_OF_A_COMMIT}").into_bytes()
}

/// None if [`commit`] never gives these bytes.
fn parse_commit(bytes: &[u8]) -> Option<(Id, Option<Id>)> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut lines = text.lines();
    let tree = lines.next()?.strip_prefix("tree ")?;
    let parent = lines.next()?.strip_prefix("parent ");
    let is_ours = is_id(tree) && parent.is_none_or(is_id) && commit(tree, parent) == bytes;
    is_ours.then(|| (tree.to_owned(), parent.map(str::to_owned)))
}

/// None if an ID is none.
pub(super) fn tree(operation: &str, record: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    for (name, id) in [(OPERATION, operation), (RECORD, record)] {
        bytes.extend_from_slice(format!("100644 {name}\0").as_bytes());
        for at in (0..id.len()).step_by(2) {
            bytes.push(u8::from_str_radix(id.get(at..at + 2)?, 16).ok()?);
        }
    }
    Some(bytes)
}

/// None if [`tree`] never gives these bytes. An ID has `len` bytes.
fn parse_tree(bytes: &[u8], len: usize) -> Option<(Id, Id)> {
    let mut rest = bytes;
    let mut id = |name: &str| {
        let entry = format!("100644 {name}\0");
        let (id, after) = rest.strip_prefix(entry.as_bytes())?.split_at_checked(len)?;
        rest = after;
        Some(hex(id))
    };
    let both = (id(OPERATION)?, id(RECORD)?);
    rest.is_empty().then_some(both)
}

/// One `git cat-file --batch`. It does not notice if an object has the bytes of another one.
struct Reader {
    child: Child,
    // None once it was told that nothing more comes.
    stdin: Option<ChildStdin>,
    stdout: Option<BufReader<ChildStdout>>,
}

impl Reader {
    fn start(git: &Git) -> Result<Self, String> {
        let mut child = git.start(&["cat-file", "--batch"])?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().map(BufReader::new);
        Ok(Self {
            child,
            stdin,
            stdout,
        })
    }

    fn read(&mut self, kind: &str, id: &str) -> Result<Vec<u8>, Failure> {
        match self.ask(id) {
            Ok(Some((found, bytes))) if found == kind => Ok(bytes),
            Ok(Some((found, _))) => Err(Failure::Corrupt(format!(
                "{id} is a {found}, and no {kind}"
            ))),
            // What it cannot read is "missing" as well, and then it says why.
            Ok(None) => Err(match self.end() {
                Ok((_, reason)) if reason.is_empty() => {
                    Failure::Corrupt(format!("{id} is missing"))
                }
                Ok((_, reason)) => Failure::Corrupt(reason),
                Err(reason) => Failure::Unavailable(reason),
            }),
            Err(error) => Err(match self.end() {
                Ok((_, reason)) if reason.contains(id) => Failure::Corrupt(reason),
                Ok((_, reason)) if !reason.is_empty() => Failure::Unavailable(reason),
                Ok(_) => Failure::Unavailable(format!("git cat-file: {error}")),
                Err(reason) => Failure::Unavailable(reason),
            }),
        }
    }

    /// Its kind and its bytes, or None if Git has no such object.
    fn ask(&mut self, id: &str) -> std::io::Result<Option<(String, Vec<u8>)>> {
        let ended = || std::io::Error::other("it has ended");
        let stdin = self.stdin.as_mut().ok_or_else(ended)?;
        stdin.write_all(format!("{id}\n").as_bytes())?;
        stdin.flush()?;
        let stdout = self.stdout.as_mut().ok_or_else(ended)?;
        let mut line = String::new();
        stdout.read_line(&mut line)?;
        let mut words = line.split_whitespace();
        if words.next() != Some(id) {
            return Err(std::io::Error::other(format!("{line:?} is no answer")));
        }
        let kind = words.next().unwrap_or_default().to_owned();
        if kind == "missing" {
            return Ok(None);
        }
        let size: u64 = words
            .next()
            .and_then(|size| size.parse().ok())
            .ok_or_else(|| std::io::Error::other(format!("{line:?} has no size")))?;
        let mut bytes = Vec::new();
        // And the end of the line.
        stdout.take(size + 1).read_to_end(&mut bytes)?;
        if bytes.pop() != Some(b'\n') || u64::try_from(bytes.len()) != Ok(size) {
            return Err(std::io::Error::other(format!("{id} was cut off")));
        }
        Ok(Some((kind, bytes)))
    }

    /// Lets it come to its end, with its exit code and all that it complained of.
    fn end(&mut self) -> Result<(i32, String), String> {
        drop(self.stdin.take());
        drop(self.stdout.take());
        let mut complaints = Vec::new();
        if let Some(mut stderr) = self.child.stderr.take() {
            stderr
                .read_to_end(&mut complaints)
                .map_err(|error| error.to_string())?;
        }
        let status = self.child.wait().map_err(|error| error.to_string())?;
        Ok((code(status)?, message(&complaints)))
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        // It ends with its input, and only then is it gone from the list of processes.
        let _ = self.end();
    }
}
