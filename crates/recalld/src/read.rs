//! A bounded line reader. Hash raw bytes (including LF), even for a gap.
//! Keep an unfinished line out of both the cursor and the reader.
use crate::{
    Result,
    files::{Input, Stamp},
    parts::BYTES,
};
use ono_harnesses::history::full::{About, Reader, What};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    os::unix::fs::MetadataExt,
    path::Path,
};

const MAX: usize = 16 * 1024 * 1024;

pub(crate) struct Cursor {
    pub stamp: Stamp,
    pub position: Position,
    id: (u64, u64),
    reader: Option<Reader>,
    hash: Sha256,
    // A later copy can be shorter than this file. Compare it without
    // opening an unchanged transcript or retaining any of its text.
    prefixes: Vec<[u8; 32]>,
}

impl Cursor {
    pub fn is_of(&self, path: &Path) -> bool {
        path.symlink_metadata()
            .is_ok_and(|m| (m.dev(), m.ino()) == self.id)
    }

    pub fn begins_with(&self, pos: Position) -> bool {
        pos.lines.checked_sub(1).and_then(|i| self.prefixes.get(i)) == Some(&pos.hash)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Position {
    pub lines: usize,
    pub bytes: u64,
    pub hash: [u8; 32],
    pub unknown: usize,
}

impl Default for Position {
    fn default() -> Self {
        Self {
            lines: 0,
            bytes: 0,
            hash: Sha256::digest([]).into(),
            unknown: 0,
        }
    }
}

pub(crate) struct Scan {
    pub cursor: Cursor,
    pub start: Position,
    pub ends: Vec<Position>,
    pub text: String,
}

impl Scan {
    pub fn offset(&self, lines: usize) -> Result<usize> {
        if lines == 0 {
            return Ok(0);
        }
        self.text
            .match_indices('\n')
            .nth(lines - 1)
            .map(|(at, _)| at + 1)
            .ok_or_else(|| "source has fewer lines than its cursor".into())
    }

    pub fn about(&self, input: &Input) -> Option<About> {
        match &self.cursor.reader {
            Some(reader) => reader.about().cloned(),
            None => input.about(),
        }
    }

    pub fn contains(&self, pos: Position) -> bool {
        let Some(n) = pos.lines.checked_sub(self.start.lines) else {
            return false;
        };
        let at = if n == 0 {
            Some(&self.start)
        } else {
            self.ends.get(n - 1)
        };
        at.is_some_and(|p| p.bytes == pos.bytes && p.hash == pos.hash)
    }

    // A re-read can use a newer reader. Keep the original count through
    // the stored cursor and count only the new suffix with this reader.
    pub fn resume(&mut self, stored: Position) -> Result<()> {
        let n = stored
            .lines
            .checked_sub(self.start.lines)
            .ok_or("cursor ahead of record")?;
        if n == 0 {
            return Ok(());
        }
        let previous = self.ends.get(n - 1).ok_or("missing stored prefix")?.unknown;
        if previous != stored.unknown {
            for end in self.ends.iter_mut().skip(n - 1) {
                end.unknown = stored
                    .unknown
                    .checked_add(end.unknown - previous)
                    .ok_or("invalid unknown line count")?;
            }
            self.cursor.position.unknown = self.ends.last().ok_or("missing last line")?.unknown;
        }
        Ok(())
    }

    fn line(&mut self, line: String, bytes: u64) {
        let pos = &mut self.cursor.position;
        if let Some(reader) = &mut self.cursor.reader {
            let events = reader.read(&line);
            pos.unknown += usize::from(events.iter().any(|e| matches!(e.what, What::Unknown(_))));
        }
        self.text.push_str(&line);
        self.text.push('\n');
        pos.lines += 1;
        pos.bytes += bytes;
        pos.hash = self.cursor.hash.clone().finalize().into();
        if self.cursor.reader.is_some() {
            self.cursor.prefixes.push(pos.hash);
        }
        self.ends.push(*pos);
    }
}

fn gap(reason: &str, bytes: u64) -> String {
    format!(r#"{{"recalld":{{"gap":"{reason}","bytes":{bytes}}}}}"#)
}

fn long_result(
    scan: &mut Scan,
    mut file: &File,
    size: u64,
    poll: &mut dyn FnMut() -> Result<()>,
) -> Result<()> {
    let mut bytes = Vec::new();
    let mut remaining = size;
    while remaining > 0 {
        let chunk = usize::try_from(remaining.min(BYTES as u64))?;
        let from = bytes.len();
        bytes.resize(from + chunk, 0);
        file.read_exact(&mut bytes[from..])?;
        if size > MAX as u64 {
            scan.cursor.hash.update(&bytes);
            bytes.clear();
        }
        remaining -= chunk as u64;
        poll()?;
    }
    if size > MAX as u64 {
        scan.line(gap("too long", size), size);
    } else if let Ok(text) = std::str::from_utf8(&bytes) {
        for raw in text.split_inclusive('\n') {
            scan.cursor.hash.update(raw.as_bytes());
            scan.line(
                raw.strip_suffix('\n').unwrap_or(raw).to_owned(),
                raw.len() as u64,
            );
        }
    } else {
        scan.cursor.hash.update(bytes);
        scan.line(gap("not UTF-8", size), size);
    }
    Ok(())
}

/// A writer may truncate and refill the same inode between passes. Verify
/// the stored prefix before reusing the parser or extending the running hash.
fn matches_prefix(
    file: &mut File,
    pos: Position,
    poll: &mut dyn FnMut() -> Result<()>,
) -> Result<bool> {
    file.rewind()?;
    let mut hash = Sha256::new();
    let mut left = pos.bytes;
    let mut buffer = vec![0; usize::try_from(left.min(BYTES as u64))?];
    while left > 0 {
        let n = usize::try_from(left.min(BYTES as u64))?;
        file.read_exact(&mut buffer[..n])?;
        hash.update(&buffer[..n]);
        left -= n as u64;
        poll()?;
    }
    Ok(hash.finalize()[..] == pos.hash)
}

pub(crate) fn scan(
    input: &mut Input,
    previous: Option<Cursor>,
    probe: bool,
    poll: &mut dyn FnMut() -> Result<()>,
) -> Result<Scan> {
    // A cached file must still participate in choosing the longest copy.
    if previous.as_ref().is_some_and(|c| c.stamp == input.stamp)
        && let Some(cursor) = previous
    {
        return Ok(Scan {
            start: cursor.position,
            cursor,
            ends: vec![],
            text: String::new(),
        });
    }
    let mut file = input.open()?;
    let input = &*input;
    let meta = file.metadata()?;
    let id = (meta.dev(), meta.ino());
    let size = input.stamp.size;
    let cursor = match previous {
        Some(mut c)
            if c.id == id
                && size > c.stamp.size
                && !input.compressed()
                && input.result.is_none()
                && matches_prefix(&mut file, c.position, poll)? =>
        {
            c.stamp = input.stamp;
            c
        }
        _ => Cursor {
            stamp: input.stamp,
            id,
            reader: if input.result.is_some() {
                None
            } else {
                Reader::new(input.harness, &input.path)
            },
            hash: Sha256::new(),
            prefixes: vec![],
            position: Position::default(),
        },
    };
    file.seek(SeekFrom::Start(cursor.position.bytes))?;
    let mut scan = Scan {
        start: cursor.position,
        cursor,
        ends: vec![],
        text: String::new(),
    };
    if input.result.is_some() {
        long_result(&mut scan, &file, size, poll)?;
        if Stamp::of(&file.metadata()?) != input.stamp {
            return Err("result changed during read".into());
        }
        return Ok(scan);
    }
    let limited = (&file).take(
        size.checked_sub(scan.start.bytes)
            .ok_or("transcript truncated")?,
    );
    let mut reader: Box<dyn BufRead> = if input.compressed() {
        Box::new(BufReader::new(zstd::Decoder::new(limited)?))
    } else {
        Box::new(BufReader::new(limited))
    };
    let mut buffer = Vec::new();
    let mut bytes = 0_u64;
    let mut hash = scan.cursor.hash.clone();
    let mut budget = BYTES;
    loop {
        let buf = reader.fill_buf()?;
        if buf.is_empty() {
            break;
        }
        let buf = &buf[..buf.len().min(budget)];
        let end = buf.iter().position(|b| *b == b'\n');
        let n = end.map_or(buf.len(), |i| i + 1);
        bytes += n as u64;
        hash.update(&buf[..n]);
        if bytes <= MAX as u64 + 1 {
            buffer.extend_from_slice(&buf[..end.unwrap_or(n)]);
        }
        reader.consume(n);
        budget -= n;
        if budget == 0 {
            poll()?;
            budget = BYTES;
        }
        if end.is_some() {
            let line = if bytes - 1 > MAX as u64 {
                buffer.clear();
                gap("too long", bytes - 1)
            } else {
                String::from_utf8(std::mem::take(&mut buffer))
                    .unwrap_or_else(|_| gap("not UTF-8", bytes - 1))
            };
            scan.cursor.hash = hash.clone();
            scan.line(line, bytes);
            bytes = 0;
            if probe && scan.about(input).is_some() {
                break;
            }
        }
    }
    drop(reader);
    if !probe
        && Stamp::of(&file.metadata()?) != input.stamp
        && (input.compressed()
            || file.metadata()?.len() < size
            || !matches_prefix(&mut file, scan.cursor.position, poll)?)
    {
        return Err("input changed during read".into());
    }
    Ok(scan)
}
