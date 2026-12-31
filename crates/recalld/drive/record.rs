//! Drive the record with synthetic harness files. The input side is modelled
//! here. Observe the output through a second connection, including the actual
//! compressed bytes, positions, rules and hashed tombstones.
#[path = "../tests/support/mod.rs"]
mod support;
use ono_harnesses::history::redact::RULES;
use recalld::{Record, Result};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, from_value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs,
    io::{self, BufRead},
};
use support::{Home, VALUE, append, meta, named, old};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Request {
    Reset,
    Step { action: String, args: Json },
    Quit,
}

fn tombstone(db: &Connection, name: &str) -> Result<bool> {
    let hash: [u8; 32] = Sha256::digest(name).into();
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM forgotten WHERE hash=?)",
        [hash],
        |r| r.get(0),
    )?)
}

fn sources(db: &Connection) -> Result<Vec<(usize, String)>> {
    let mut sources = Vec::new();
    let mut query = db.prepare("SELECT id,name,lines,bytes,hash FROM source ORDER BY id")?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let mut text = Vec::new();
        let mut parts = db.prepare("SELECT data FROM part WHERE source=? ORDER BY first")?;
        for raw in parts.query_map([row.get::<_, i64>(0)?], |p| p.get::<_, Vec<u8>>(0))? {
            zstd::stream::copy_decode(&raw?[..], &mut text)?;
        }
        // These two drives have no secrets: all raw bytes must round trip.
        assert_eq!(row.get::<_, usize>(3)?, text.len());
        assert_eq!(row.get::<_, Vec<u8>>(4)?, Sha256::digest(&text).to_vec());
        let text = String::from_utf8(text)?;
        assert_eq!(row.get::<_, usize>(2)?, text.lines().count());
        sources.push((row.get::<_, String>(1)?.parse()?, text));
    }
    Ok(sources)
}

struct World {
    writer: Option<Record>,
    reader: Option<Connection>,
    home: Home,
}

impl World {
    fn new() -> Self {
        let home = Home::new();
        Self {
            writer: Some(home.record()),
            reader: None,
            home,
        }
    }
    fn writer(&mut self) -> Result<&mut Record> {
        self.writer.as_mut().ok_or_else(|| "writer down".into())
    }
    fn reopen(&mut self) {
        self.writer = None;
        self.writer = Some(self.home.record());
    }
}

#[derive(Default)]
struct Store {
    lines: Vec<u8>,
    written: u8,
    rewrites: u8,
    known: bool,
    generation: usize,
}

impl Store {
    fn step(&mut self, w: &mut World, action: &str) -> Result<Json> {
        match action {
            "reset" => {
                w.home.claude("store", "");
            }
            "Store::harness_writes" => {
                self.written += 1;
                self.lines.push(self.written);
                append(
                    &w.home.0.join(".claude/projects/-work/store.jsonl"),
                    format!("{}\n", self.written),
                );
            }
            "Store::crashes" => {
                w.writer = None;
                self.known = false;
            }
            "Store::starts" => w.reopen(),
            "Store::record_copy" => {
                w.writer()?.pass()?;
                self.known = w.writer()?.status()?.sessions != 0;
            }
            "Store::record_rewrite" => {
                self.rewrites += 1;
                self.lines.remove(0);
                self.known = false;
                w.home.claude(
                    "store",
                    &self
                        .lines
                        .iter()
                        .map(|v| format!("{v}\n"))
                        .collect::<String>(),
                );
            }
            "Store::record_forget" => {
                w.writer()?.forget("claude-store")?;
                self.known = false;
            }
            _ => return Err(format!("unexpected store step {action}").into()),
        }
        let db = w.home.db();
        let mut record = [Vec::<u8>::new(), Vec::new()];
        for (n, text) in sources(&db)? {
            self.generation = n;
            record[n] = text
                .lines()
                .map(str::parse)
                .collect::<std::result::Result<_, _>>()?;
        }
        Ok(json!({
            "file":{"Some":self.lines},"next_line":self.written+1,"rewrites":self.rewrites,"age":0,
            "record":[[0,record[0]],[1,record[1]]],"generation":self.generation,"position":record[self.generation].len(),
            "forgetting":if tombstone(&db,"claude-store")?{"Done"}else{"Nobody"},
            "index":[],"indexed":[[0,0],[1,0]],"beside":"None","up":w.writer.is_some(),"known":self.known,
            "taken":"None","unnoted":"None","had_time":false,"lost":false,"excused":false
        }))
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, Ord, PartialOrd, Eq, PartialEq)]
struct Numbered {
    file: usize,
    number: usize,
}

#[derive(Default)]
struct Files {
    files: [Vec<Numbered>; 3],
    written: BTreeSet<Numbered>,
    given_up: BTreeSet<Numbered>,
    rewrites: usize,
}

fn entries<T>(values: &[T]) -> Vec<(usize, &T)> {
    (1..).zip(values).collect()
}

impl Files {
    fn write(&mut self, file: usize, number: usize) {
        let line = Numbered { file, number };
        self.files[file - 1].push(line);
        self.written.insert(line);
    }
    fn step(&mut self, w: &mut World, action: &str, args: Json) -> Result<Json> {
        match action {
            "reset" => self.write(1, 1),
            "Files::harness_writes" => {
                let [f]: [usize; 1] = from_value(args)?;
                let last = self.files[f - 1].last().ok_or("missing file")?.number;
                self.write(f, last + 1);
            }
            "Files::person_goes_back" => {
                let [f, to]: [usize; 2] = from_value(args)?;
                self.given_up
                    .extend(self.written.iter().filter(|l| l.number >= to).copied());
                self.write(f + 1, to);
            }
            "Files::harness_writes_it_anew" => {
                let [f]: [usize; 1] = from_value(args)?;
                self.files[f - 1].remove(1);
                self.rewrites += 1;
            }
            "Files::pass_goes_on" | "Files::pass_begins_a_source" => {
                // A step offers exactly one file. Source selection belongs to the writer.
                let [f, _]: [usize; 2] = from_value(args)?;
                let mut body = String::new();
                let mut earlier = 0;
                for line in &self.files[f - 1] {
                    earlier = body.len();
                    body.push_str(&serde_json::to_string(line)?);
                    body.push('\n');
                }
                let path = w.home.codex("files", &format!("file{f}"), &body);
                w.writer()?.pass()?;
                // Rediscover a shorter copy beside the unchanged original.
                // Neither the extra file nor another pass may add a source.
                if earlier != 0 {
                    let other = w.home.codex("files", "earlier", &body[..earlier]);
                    w.writer()?.pass()?;
                    w.writer()?.pass()?;
                    fs::remove_file(other)?;
                }
                fs::remove_file(path)?;
            }
            _ => return Err(format!("unexpected files step {action}").into()),
        }
        let mut record: [Vec<Numbered>; 5] = Default::default();
        for (n, text) in sources(&w.home.db())? {
            let mut lines = text.lines();
            assert_eq!(lines.next(), Some(meta("files", None).as_str()));
            record[n] = lines
                .map(serde_json::from_str)
                .collect::<serde_json::Result<_>>()?;
        }
        Ok(
            json!({"files":entries(&self.files),"record":entries(&record),"rewrites":self.rewrites,
            "indexed":entries(&[0;5]),"marked":[],"written":self.written,"given_up":self.given_up}),
        )
    }
}

#[derive(Default)]
struct Family {
    begun: Vec<String>,
    asked: bool,
    done: bool,
}
const TREE: [(&str, &str, Option<&str>); 3] = [
    ("First", "root", None),
    ("Subagent", "child", Some("root")),
    ("Its", "leaf", Some("child")),
];

impl Family {
    fn step(&mut self, w: &mut World, action: &str, args: Json) -> Result<Json> {
        match action {
            "reset" => self.begun.push("First".into()),
            "Family::begins" => {
                let [m]: [String; 1] = from_value(args)?;
                self.begun.push(m);
            }
            "Family::pass_sees" => {
                let [m]: [String; 1] = from_value(args)?;
                let (_, id, parent) = TREE
                    .iter()
                    .find(|(v, _, _)| m == *v)
                    .ok_or("unknown member")?;
                w.home.write(
                    &format!(".codex/sessions/{id}.jsonl"),
                    format!("{}\n", meta(id, *parent)),
                );
                w.writer()?.pass()?;
            }
            "Family::person_forgets" => {
                let err = w
                    .writer()?
                    .forget_with("codex-root", &mut |_| Err("after tombstones".into()))
                    .expect_err("missing cut point");
                assert_eq!(err.to_string(), "after tombstones");
                self.asked = true;
            }
            "Family::removes" => {
                w.reopen();
                self.done = true;
            }
            _ => return Err(format!("unexpected family step {action}").into()),
        }
        let db = w.home.db();
        let mut record = Vec::new();
        let mut tombstones = Vec::new();
        for (m, id, _) in TREE {
            let name = format!("codex-{id}");
            if db.query_row(
                "SELECT EXISTS(SELECT 1 FROM session WHERE name=?)",
                [&name],
                |r| r.get::<_, bool>(0),
            )? {
                record.push(m);
            }
            if tombstone(&db, &name)? {
                tombstones.push(m);
            }
        }
        Ok(
            json!({"begun":self.begun,"files":self.begun,"record":record,"tombstones":tombstones,
            "is_asked":self.asked,"is_done":self.done,"is_cut_off":false}),
        )
    }
}

#[derive(Default)]
struct Cleans {
    new_rules: [bool; 2],
    forgotten: bool,
}

fn wording(line: Option<&str>) -> Json {
    match line {
        None => json!("None"),
        Some(v) if v.contains(VALUE) => json!({"Some":"WithSecret"}),
        Some(v) => {
            assert!(v.contains("[REDACTED:"));
            json!({"Some":"Redacted"})
        }
    }
}

impl Cleans {
    fn step(&mut self, w: &mut World, action: &str) -> Result<Json> {
        match action {
            "reset" => {
                w.home.result("clean", "first.txt", format!("{VALUE}\n"));
                w.writer()?.pass()?;
                old(&w.home);
            }
            "Cleans::late_name" => {
                // The finished result is already in the record. A later
                // rewrite cannot replace it or block the late name.
                w.home
                    .result("clean", "first.txt", "x".repeat(VALUE.len() + 1));
                w.home.claude("clean", &format!("{}\n", named()));
                w.writer()?.pass()?;
            }
            "Cleans::search_begins" => {
                let reader = Connection::open_with_flags(
                    w.home.dir().join("record.db"),
                    OpenFlags::SQLITE_OPEN_READ_ONLY,
                )?;
                reader.execute_batch("BEGIN; SELECT * FROM part")?;
                w.reader = Some(reader);
            }
            "Cleans::search_ends" => w
                .reader
                .take()
                .ok_or("no search")?
                .execute_batch("ROLLBACK")?,
            "Cleans::record_redact" | "Cleans::record_forget" => {
                let mut reader = w.reader.take();
                let mut release = |r: &Record| -> Result<()> {
                    if r.status()?.progress.waiting_for_readers
                        && let Some(conn) = reader.take()
                    {
                        conn.execute_batch("ROLLBACK")?;
                    }
                    Ok(())
                };
                if action == "Cleans::record_forget" {
                    w.writer()?.forget_with("claude-clean", &mut release)?;
                    self.forgotten = true;
                } else {
                    w.writer()?.redact(&mut release)?;
                }
                assert!(
                    reader.is_none(),
                    "command reported completion with a pinned log"
                );
                assert_eq!(fs::metadata(w.home.dir().join("record.db-wal"))?.len(), 0);
            }
            _ => return Err(format!("unexpected cleans step {action}").into()),
        }
        let db = w.home.db();
        let text = w.home.text("claude-clean");
        let mut lines = text.lines();
        let repeat = lines.next();
        let name = lines.next();
        assert_eq!(lines.next(), None);
        let has_row = w.home.scalar("SELECT count(*) FROM session") != 0;
        if has_row {
            let mut rules = Vec::new();
            for row in db
                .prepare("SELECT rules,lines FROM part ORDER BY source,first")?
                .query_map([], |r| Ok((r.get::<_, u32>(0)?, r.get::<_, usize>(1)?)))?
            {
                let (rule, n) = row?;
                rules.extend(std::iter::repeat_n(rule == RULES, n));
            }
            assert_eq!(rules.len(), text.lines().count());
            self.new_rules = [rules.get(1) == Some(&true), rules[0]];
        }
        let search = if w.reader.is_some() {
            json!({"Some":{"has_secret":text.contains(VALUE),"has_session":has_row}})
        } else {
            json!("None")
        };
        Ok(
            json!({"up":true,"is_newer":true,"knows":name.is_some(),"files":["NamesIt","RepeatsIt"],
            "has_row":has_row,"record":[["NamesIt",wording(name)],["RepeatsIt",wording(repeat)]],
            "by_newer":[["NamesIt",self.new_rules[0]],["RepeatsIt",self.new_rules[1]]],
            "index":[["NamesIt","None"],["RepeatsIt","None"]],"traces":[],"job":"Rests",
            "has_tombstone":tombstone(&db,"claude-clean")?,"search":search,"is_between":false,
            "said_clean":false,"said_forgotten":self.forgotten,"is_cut_off":false}),
        )
    }
}

fn main() -> Result<()> {
    let model = std::env::args().nth(1).ok_or("missing model")?;
    let mut run = None;
    for line in io::stdin().lock().lines() {
        let (action, args) = match serde_json::from_str(&line?)? {
            Request::Quit => break,
            Request::Reset => {
                run = Some((
                    World::new(),
                    Store::default(),
                    Files::default(),
                    Cleans::default(),
                    Family::default(),
                ));
                (String::from("reset"), Json::Null)
            }
            Request::Step { action, args } => (action, args),
        };
        let (w, store, files, cleans, family) = run.as_mut().ok_or("expected reset")?;
        let state = match model.as_str() {
            "store" => store.step(w, &action)?,
            "files" => files.step(w, &action, args)?,
            "cleans" => cleans.step(w, &action)?,
            "family" => family.step(w, &action, args)?,
            _ => return Err("unknown model".into()),
        };
        println!("{}", json!({"outcome":"took","state":state}));
    }
    Ok(())
}
