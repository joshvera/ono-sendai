//! A synthetic harness home. No tests start the service or use an installed harness.
#![allow(dead_code)]
use recalld::{Record, directory};
use rusqlite::Connection;
use serde_json::json;
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

pub struct Home(pub PathBuf);

impl Home {
    pub fn new() -> Self {
        Self::below(&std::env::temp_dir())
    }
    /// The path of a socket can only have about 100 bytes.
    pub fn short() -> Self {
        Self::below(Path::new("/tmp"))
    }
    fn below(root: &Path) -> Self {
        let root = root.canonicalize().unwrap();
        for i in 0.. {
            let home = root.join(format!("record-test-{}-{i}", std::process::id()));
            match fs::create_dir(&home) {
                Ok(()) => return Self(home),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("cannot prepare test home: {e}"),
            }
        }
        unreachable!()
    }

    pub fn write(&self, path: &str, data: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, data).unwrap();
        path
    }
    pub fn record(&self) -> Record {
        Record::open(&self.0).unwrap()
    }
    pub fn dir(&self) -> PathBuf {
        directory(&self.0)
    }
    pub fn db(&self) -> Connection {
        Connection::open(self.dir().join("record.db")).unwrap()
    }
    pub fn claude(&self, id: &str, text: &str) -> PathBuf {
        self.write(&format!(".claude/projects/-work/{id}.jsonl"), text)
    }
    pub fn result(&self, id: &str, file: &str, data: impl AsRef<[u8]>) -> PathBuf {
        let path = self.write(
            &format!(".claude/projects/-work/{id}/tool-results/{file}"),
            data,
        );
        age(&path);
        path
    }
    pub fn codex(&self, id: &str, path: &str, body: &str) -> PathBuf {
        self.write(
            &format!(".codex/sessions/{path}.jsonl"),
            format!("{}\n{body}", meta(id, None)),
        )
    }
    pub fn agy(&self, id: &str, text: &str) -> PathBuf {
        self.write(
            &format!(
                ".gemini/antigravity-cli/brain/{id}/.system_generated/logs/transcript_full.jsonl"
            ),
            text,
        )
    }
    pub fn text(&self, name: &str) -> String {
        let db = self.db();
        let mut sql=db.prepare("SELECT data FROM part p JOIN source f ON f.id=p.source JOIN session s ON s.id=f.session WHERE s.name=? ORDER BY f.id,p.first").unwrap();
        let mut text = String::new();
        for raw in sql.query_map([name], |r| r.get::<_, Vec<u8>>(0)).unwrap() {
            let bytes = zstd::decode_all(&raw.unwrap()[..]).unwrap();
            text.push_str(std::str::from_utf8(&bytes).unwrap());
        }
        text
    }
    pub fn scalar(&self, sql: &str) -> i64 {
        self.db().query_row(sql, [], |r| r.get(0)).unwrap()
    }
    pub fn contains_bytes(&self, marker: &str) -> bool {
        fs::read_dir(self.dir()).unwrap().any(|entry| {
            let bytes = fs::read(entry.unwrap().path()).unwrap();
            bytes.windows(marker.len()).any(|w| w == marker.as_bytes())
        })
    }
    pub fn absent(&self, marker: &str) {
        assert!(!self.contains_bytes(marker), "retired bytes still on disk");
    }
}
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
pub fn age(path: &Path) {
    File::open(path)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(10))
        .unwrap();
}
pub fn append(path: &Path, bytes: impl AsRef<[u8]>) {
    File::options()
        .append(true)
        .open(path)
        .unwrap()
        .write_all(bytes.as_ref())
        .unwrap();
}
pub fn meta(id: &str, parent: Option<&str>) -> String {
    json!({"type":"session_meta","payload":{"id":id,"parent_thread_id":parent}}).to_string()
}
pub fn line(text: &str) -> String {
    format!("{}\n", json!({"type":"user","message":{"content":text}}))
}
pub fn old(home: &Home) {
    home.db().execute("UPDATE part SET rules=0", []).unwrap();
}
pub const VALUE: &str = "a1B2c3D4e5F6g7H8";
pub fn named() -> String {
    format!("password={VALUE}")
}
