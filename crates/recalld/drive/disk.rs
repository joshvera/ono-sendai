//! The database as it is on the disk. It is copied first: a reader of the
//! original could empty its log, or keep it from being emptied.
use crate::support::Home;
use recalld::Result;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use std::{fs, path::PathBuf};

pub struct Source {
    /// A number for a transcript, or the name of a long result's file.
    pub name: String,
    pub path: PathBuf,
    pub mtime: i64,
    /// How far it has read, as it is stored.
    pub lines: usize,
    pub text: String,
    /// The rules of each of its parts.
    pub rules: Vec<u32>,
}

pub struct Disk {
    db: Connection,
    bytes: Vec<u8>,
    pub log_is_empty: bool,
    /// Of all sessions. Also one that has lost the row of its session.
    pub sources: Vec<Source>,
}

impl Disk {
    pub fn look(home: &Home) -> Result<Self> {
        // The index is step 3. As long as there is no file, it is empty.
        if home.dir().join("index.db").try_exists()? {
            return Err("there is an index now, and the drives have to look at it".into());
        }
        let copy = home.0.join("copy");
        let _ = fs::remove_dir_all(&copy);
        fs::create_dir(&copy)?;
        let mut bytes = Vec::new();
        let mut log = 0;
        for name in ["record.db", "record.db-wal"] {
            let path = home.dir().join(name);
            if path.try_exists()? {
                let data = fs::read(path)?;
                fs::write(copy.join(name), &data)?;
                log = data.len();
                bytes.extend(data);
            } else {
                log = 0;
            }
        }
        let db = Connection::open(copy.join("record.db"))?;
        let sources = sources(&db)?;
        Ok(Self {
            db,
            bytes,
            log_is_empty: log == 0,
            sources,
        })
    }

    pub fn source(&self, name: &str) -> Option<&Source> {
        self.sources.iter().find(|source| source.name == name)
    }

    pub fn has(&self, text: &str) -> bool {
        self.bytes.windows(text.len()).any(|w| w == text.as_bytes())
    }

    pub fn has_session(&self, name: &str) -> Result<bool> {
        Ok(self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM session WHERE name=?)",
            [name],
            |r| r.get(0),
        )?)
    }

    pub fn has_tombstone(&self, name: &str) -> Result<bool> {
        let hash: [u8; 32] = Sha256::digest(name).into();
        Ok(self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM forgotten WHERE hash=?)",
            [hash],
            |r| r.get(0),
        )?)
    }

    pub fn lines_of(&self, session: &str) -> Result<Option<usize>> {
        Ok(self
            .db
            .query_row(
                "SELECT sum(f.lines) FROM source f JOIN session s ON s.id=f.session
                 WHERE s.name=? GROUP BY s.id",
                [session],
                |r| r.get(0),
            )
            .optional()?)
    }
}

fn sources(db: &Connection) -> Result<Vec<Source>> {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};
    let mut found = Vec::new();
    let mut query = db.prepare("SELECT id,name,path,lines,mtime FROM source")?;
    let mut rows = query.query([])?;
    let mut parts = db.prepare("SELECT data,rules FROM part WHERE source=? ORDER BY first")?;
    while let Some(row) = rows.next()? {
        let mut text = String::new();
        let mut rules = Vec::new();
        let mut of_this = parts.query([row.get::<_, i64>(0)?])?;
        while let Some(part) = of_this.next()? {
            text += &String::from_utf8(zstd::decode_all(part.get_ref(0)?.as_blob()?)?)?;
            rules.push(part.get(1)?);
        }
        found.push(Source {
            name: row.get(1)?,
            path: PathBuf::from(OsString::from_vec(row.get(2)?)),
            lines: row.get(3)?,
            mtime: row.get(4)?,
            text,
            rules,
        });
    }
    Ok(found)
}

/// A map is a list of pairs in Spock's JSON.
pub fn pairs<K: Into<Json>, V: Into<Json>>(of: impl IntoIterator<Item = (K, V)>) -> Json {
    of.into_iter()
        .map(|(k, v)| json!([k.into(), v.into()]))
        .collect()
}
