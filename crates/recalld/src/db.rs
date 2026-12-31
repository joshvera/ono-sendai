use crate::Result;
use rusqlite::{Connection, OpenFlags};
use std::{
    fs::{self, DirBuilder, File, OpenOptions},
    io::ErrorKind,
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    },
    path::Path,
    time::Duration,
};

const SCHEMA: &str = "
CREATE TABLE session(
 id INTEGER PRIMARY KEY, name TEXT UNIQUE NOT NULL, harness TEXT NOT NULL, parent TEXT,
 folder TEXT, repository TEXT, branch TEXT, started INTEGER, more_secrets INTEGER NOT NULL
);
CREATE INDEX children ON session(parent);
CREATE TABLE source(
 id INTEGER PRIMARY KEY, session INTEGER NOT NULL REFERENCES session ON DELETE CASCADE,
 name TEXT NOT NULL, path BLOB NOT NULL, size INTEGER NOT NULL, mtime INTEGER NOT NULL,
 lines INTEGER NOT NULL, bytes INTEGER NOT NULL, hash BLOB NOT NULL, unknown INTEGER NOT NULL,
 UNIQUE(session,name)
);
CREATE INDEX by_path ON source(path);
CREATE TABLE part(
 source INTEGER NOT NULL REFERENCES source ON DELETE CASCADE, first INTEGER NOT NULL,
 lines INTEGER NOT NULL, rules INTEGER NOT NULL, data BLOB NOT NULL, PRIMARY KEY(source,first)
) WITHOUT ROWID;
CREATE TABLE forgotten(hash BLOB PRIMARY KEY) WITHOUT ROWID;
PRAGMA user_version=1;";

pub(crate) fn private_directory(dir: &Path) -> Result<()> {
    // SAFETY: geteuid takes no arguments and cannot fail.
    owned_directory(dir, unsafe { libc::geteuid() })
}

fn owned_directory(dir: &Path, owner: u32) -> Result<()> {
    let meta = dir.symlink_metadata()?;
    if !meta.is_dir() || meta.uid() != owner || meta.mode() & 0o077 != 0 {
        return Err(
            "recalld directory must be a private directory owned by this user (0700), not a link"
                .into(),
        );
    }
    Ok(())
}

fn regular(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(m) if m.is_file() => Ok(true),
        Ok(_) => Err("expected a regular file, not a link or device".into()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// Never create a log to read a dormant WAL database. Immutable would miss
/// committed pages in a live one, so use SQLite's ordinary read lock there.
pub(crate) fn readonly(path: &Path) -> Result<Connection> {
    let mut flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let sidecar = |suffix: &str| {
        let mut p = path.as_os_str().to_owned();
        p.push(suffix);
        regular(Path::new(&p))
    };
    sidecar("-shm")?;
    sidecar("-journal")?;
    let conn = if sidecar("-wal")? {
        Connection::open_with_flags(path, flags)?
    } else {
        flags |= OpenFlags::SQLITE_OPEN_URI;
        let mut uri = String::from("file:");
        for &b in path.as_os_str().as_bytes() {
            if b == b'/' || b.is_ascii_alphanumeric() {
                uri.push(char::from(b));
            } else {
                use std::fmt::Write;
                write!(uri, "%{b:02X}")?;
            }
        }
        uri.push_str("?immutable=1");
        Connection::open_with_flags(uri, flags)?
    };
    conn.busy_timeout(Duration::from_millis(200))?;
    Ok(conn)
}

fn inspect(path: &Path) -> Result<i64> {
    let conn = readonly(path)?;
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    match version {
        0 if !conn.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema)", [], |r| {
            r.get::<_, bool>(0)
        })? => {}
        1 => {
            conn.prepare("SELECT s.id,s.name,s.harness,s.parent,s.folder,s.repository,s.branch,s.started,s.more_secrets,
                f.id,f.session,f.name,f.path,f.size,f.mtime,f.lines,f.bytes,f.hash,f.unknown,
                p.source,p.first,p.lines,p.rules,p.data,t.hash FROM session s,source f,part p,forgotten t")?;
            if conn.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))? != "ok"
                || conn.prepare("PRAGMA foreign_key_check")?.exists([])?
            {
                return Err("damaged record.db".into());
            }
        }
        _ => return Err(format!("unsupported record.db schema version {version}").into()),
    }
    Ok(version)
}

pub(crate) fn prepare(directory: &Path) -> Result<()> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(directory)?;
    private_directory(directory)
}

pub(crate) fn open(directory: &Path) -> Result<(Connection, File)> {
    prepare(directory)?;
    let directory = directory.canonicalize()?;
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(directory.join("lock"))?;
    lock.try_lock()
        .map_err(|_| "recalld directory is already locked")?;
    let path = directory.join("record.db");
    let version = if regular(&path)? {
        if path.metadata()?.len() == 0 {
            return Err("empty record.db".into());
        }
        inspect(&path)?
    } else {
        for file in [
            "index.db",
            "record.db-wal",
            "record.db-shm",
            "record.db-journal",
        ] {
            if regular(&directory.join(file))? {
                return Err("record.db is missing".into());
            }
        }
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        0
    };
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    let mut db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    db.busy_timeout(Duration::ZERO)?;
    let mode: String = db.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
    if mode != "wal" {
        return Err("record.db requires WAL".into());
    }
    db.execute_batch(
        "PRAGMA synchronous=FULL; PRAGMA fullfsync=ON; PRAGMA secure_delete=ON;
        PRAGMA foreign_keys=ON; PRAGMA temp_store=MEMORY;",
    )?;
    if version == 0 {
        let tx = db.transaction()?;
        tx.execute_batch(SCHEMA)?;
        tx.commit()?;
    }
    Ok((db, lock))
}

#[test]
fn a_private_directory_owned_by_another_user_is_refused() {
    let home = crate::support::Home::new();
    let dir = home.dir();
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .unwrap();
    let owner = dir.symlink_metadata().unwrap().uid();
    owned_directory(&dir, owner).unwrap();
    assert!(owned_directory(&dir, owner.wrapping_add(1)).is_err());
}
