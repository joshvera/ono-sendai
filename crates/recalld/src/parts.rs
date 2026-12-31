//! Only redacted, whole lines enter a frame. The source cursor is committed
//! by the caller in the same transaction as the last frame.
use crate::Result;
use ono_harnesses::history::redact::{RULES, Secrets};
use rusqlite::{Connection, OptionalExtension, params};
use std::io::Write;

pub(crate) const BYTES: usize = 4 * 1024 * 1024;
pub(crate) const LINES: usize = 5000;

struct Part {
    first: usize,
    lines: usize,
    data: String,
}

impl Part {
    fn empty(first: usize) -> Self {
        Self {
            first,
            lines: 0,
            data: String::new(),
        }
    }

    fn unpack(first: usize, lines: usize, data: &[u8]) -> Result<Self> {
        let data = String::from_utf8(zstd::decode_all(data)?)?;
        if !data.ends_with('\n') || data.matches('\n').count() != lines {
            return Err("damaged record part".into());
        }
        Ok(Self { first, lines, data })
    }

    fn push(&mut self, line: &str) -> bool {
        if self.lines > 0 && (self.lines >= LINES || self.data.len() + line.len() + 1 > BYTES) {
            return false;
        }
        self.lines += 1;
        self.data.push_str(line);
        self.data.push('\n');
        true
    }

    fn store(&self, db: &Connection, source: i64) -> Result<()> {
        let mut encoder = zstd::Encoder::new(Vec::new(), 3)?;
        encoder.include_checksum(true)?;
        encoder.write_all(self.data.as_bytes())?;
        let data = encoder.finish()?;
        db.execute("INSERT INTO part(source,first,lines,rules,data) VALUES(?,?,?,?,?)
            ON CONFLICT(source,first) DO UPDATE SET lines=excluded.lines,rules=excluded.rules,data=excluded.data",
            params![source,self.first,self.lines,RULES,data])?;
        Ok(())
    }
}

pub(crate) fn append(
    db: &Connection,
    source: i64,
    position: usize,
    lines: &[String],
) -> Result<usize> {
    let last = db
        .query_row(
            "SELECT first,lines,data,rules FROM part WHERE source=? ORDER BY first DESC LIMIT 1",
            [source],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get::<_, Vec<u8>>(2)?,
                    r.get::<_, u32>(3)?,
                ))
            },
        )
        .optional()?;
    let mut part = match last {
        Some((first, count, data, rules)) if rules == RULES && first + count == position + 1 => {
            Part::unpack(first, count, &data)?
        }
        None if position == 0 => Part::empty(1),
        _ => return Err("record part is out of date".into()),
    };
    let mut taken = 0;
    for line in lines {
        if !part.push(line) {
            if taken > 0 {
                break;
            }
            part = Part::empty(position + 1);
            part.push(line);
        }
        taken += 1;
    }
    if taken > 0 {
        part.store(db, source)?;
    }
    Ok(taken)
}

fn contents(db: &Connection, source: i64) -> Result<String> {
    let mut text = String::new();
    let mut query =
        db.prepare("SELECT first,lines,data FROM part WHERE source=? ORDER BY first")?;
    let mut rows = query.query([source])?;
    let mut next = 1;
    while let Some(r) = rows.next()? {
        let part = Part::unpack(r.get(0)?, r.get(1)?, r.get_ref(2)?.as_blob()?)?;
        if next != part.first {
            return Err("gap between record parts".into());
        }
        next += part.lines;
        text.push_str(&part.data);
    }
    Ok(text)
}

pub(crate) fn gather(secrets: &mut Secrets, result: bool, text: &str) -> bool {
    if result {
        return secrets.gather_text(text);
    }
    let mut new = false;
    for line in text.split_terminator('\n') {
        new |= secrets.gather_line(line);
    }
    new
}

pub(crate) fn redact(secrets: &Secrets, result: bool, text: &str) -> Result<Vec<String>> {
    let lines: Vec<String> = if result {
        secrets
            .redact_text(text)
            .split_terminator('\n')
            .map(String::from)
            .collect()
    } else {
        text.split_terminator('\n')
            .map(|line| secrets.redact_line(line).into_owned())
            .collect()
    };
    if lines.len() != text.split_terminator('\n').count() {
        return Err("redaction changed the line count".into());
    }
    Ok(lines)
}

/// One transaction for every source in the session, including unchanged parts.
/// Gather first, since a name in the final part may clean a copy in the first.
pub(crate) fn clean(db: &mut Connection, name: &str, secrets: &mut Secrets) -> Result<usize> {
    let sources=db.prepare("SELECT f.id,f.name FROM source f JOIN session s ON s.id=f.session WHERE s.name=? ORDER BY f.id")?
        .query_map([name],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?.ends_with(".txt"))))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for &(source, result) in &sources {
        gather(secrets, result, &contents(db, source)?);
    }
    let tx = db.transaction()?;
    let mut changed = 0;
    for (source, result) in sources {
        let text = contents(&tx, source)?;
        let lines = redact(secrets, result, &text)?;
        let count = text
            .split_terminator('\n')
            .zip(&lines)
            .filter(|(before, after)| before != after)
            .count();
        changed += count;
        if count == 0 {
            tx.execute(
                "UPDATE part SET rules=? WHERE source=? AND rules<?",
                params![RULES, source, RULES],
            )?;
            continue;
        }
        // Labels may expand a line, so re-pack at whole line boundaries.
        tx.execute("DELETE FROM part WHERE source=?", [source])?;
        let mut part = Part::empty(1);
        for (i, line) in lines.iter().enumerate() {
            if !part.push(line) {
                part.store(&tx, source)?;
                part = Part::empty(i + 1);
                part.push(line);
            }
        }
        if part.lines != 0 {
            part.store(&tx, source)?;
        }
    }
    tx.execute(
        "UPDATE session SET more_secrets=more_secrets OR ? WHERE name=?",
        params![secrets.has_more(), name],
    )?;
    tx.commit()?;
    Ok(changed)
}
