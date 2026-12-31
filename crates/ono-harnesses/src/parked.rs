//! Claude Code can move a conversation into a background session, with a new ID, while the
//! process that had it stays in its tab (the left arrow on an empty composer does). Its hooks,
//! its screen and its statuses do not tell. Only its record in `sessions/<pid>.json` does,
//! which is not documented (seen with 2.1.358). The same records say which processes have a
//! conversation at all.

use serde::Deserialize;
use std::{fs, io, path::Path};

/// The background session that has a conversation now.
#[derive(Debug, PartialEq, Eq)]
pub struct Parked {
    /// What `claude stop` and `claude attach` take. None if it is not safe to print.
    pub job: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    pid: u32,
    session_id: String,
    parked_job_id: Option<String>,
    /// In ms since 1970, a moment after the process started.
    started_at: Option<u64>,
}

/// What the processes of Claude Code say of themselves. One that is gone or half written is
/// another process's, or is read the next time.
fn records(config_dir: &Path) -> io::Result<Vec<Record>> {
    let entries = match fs::read_dir(config_dir.join("sessions")) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    let mut records = vec![];
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "json")
            && let Ok(bytes) = fs::read(&path)
            && let Ok(record) = serde_json::from_slice(&bytes)
        {
            records.push(record);
        }
    }
    Ok(records)
}

/// The clock can be set back between the start of a process and what it writes about it.
const CLOCK_MS: u64 = 10_000;

/// The pid of a running process of Claude Code that has `conversation`, in the foreground or
/// not. `started` says when the process with a pid started, in ms since 1970, or None if
/// there is none. A process that was killed leaves its record behind, and a later one can
/// have its pid.
pub fn running(
    config_dir: &Path,
    conversation: &str,
    started: impl Fn(u32) -> Option<u64>,
) -> io::Result<Option<u32>> {
    let has_it = |record: &Record| {
        let is_its_own = |started: u64| {
            let noted = record.started_at;
            noted.is_none_or(|noted| started <= noted.saturating_add(CLOCK_MS))
        };
        record.session_id == conversation && started(record.pid).is_some_and(is_its_own)
    };
    let found = records(config_dir)?.into_iter().find(has_it);
    Ok(found.map(|record| record.pid))
}

/// Where `conversation` has moved, if a running process of Claude Code, as configured in
/// `config_dir`, says that it has.
pub fn parked(
    config_dir: &Path,
    conversation: &str,
    is_running: impl Fn(u32) -> bool,
) -> io::Result<Option<Parked>> {
    for record in records(config_dir)? {
        if record.session_id != conversation || !is_running(record.pid) {
            continue;
        }
        if let Some(job) = record.parked_job_id {
            // It is told to a person, to be typed into a shell. Whatever it says, it has moved.
            let is_plain =
                !job.is_empty() && job.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
            let job = is_plain.then_some(job);
            return Ok(Some(Parked { job }));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_running_process_of_this_conversation_says_that_it_moved() {
        let config = std::env::temp_dir().join(format!("ono-parked-{}", std::process::id()));
        let records = config.join("sessions");
        fs::create_dir_all(&records).unwrap();
        let none = |_: u32| false;
        let all = |_: u32| true;
        assert_eq!(parked(&config.join("no"), "a", all).unwrap(), None);
        fs::write(records.join("1.json"), r#"{"pid":1,"sessionId":"a"}"#).unwrap();
        fs::write(records.join("2.json"), "{").unwrap();
        assert_eq!(parked(&config, "a", all).unwrap(), None);
        let moved = r#"{"pid":3,"sessionId":"a","parkedJobId":"3342c65f"}"#;
        fs::write(records.join("3.json"), moved).unwrap();
        let job = Some("3342c65f".into());
        assert_eq!(parked(&config, "a", all).unwrap(), Some(Parked { job }));
        assert_eq!(parked(&config, "a", none).unwrap(), None);
        assert_eq!(parked(&config, "b", all).unwrap(), None);
        for odd in ["", "a b; rm", "a_b"] {
            let moved = format!(r#"{{"pid":3,"sessionId":"a","parkedJobId":"{odd}"}}"#);
            fs::write(records.join("3.json"), moved).unwrap();
            assert_eq!(
                parked(&config, "a", all).unwrap(),
                Some(Parked { job: None })
            );
        }
        fs::remove_dir_all(config).unwrap();
    }

    #[test]
    fn a_record_counts_only_for_the_process_that_wrote_it() {
        let config = std::env::temp_dir().join(format!("ono-running-{}", std::process::id()));
        let records = config.join("sessions");
        let at = |ms: u64| move |pid: u32| (pid == 7).then_some(ms);
        assert_eq!(running(&config, "a", at(1)).unwrap(), None);
        fs::create_dir_all(&records).unwrap();
        let write = |text: &str| fs::write(records.join("7.json"), text).unwrap();
        write(r#"{"pid":7,"sessionId":"a","startedAt":100000}"#);
        assert_eq!(running(&config, "a", at(99_800)).unwrap(), Some(7));
        assert_eq!(running(&config, "b", at(99_800)).unwrap(), None);
        assert_eq!(running(&config, "a", |_| None).unwrap(), None);
        // Another program has the pid by now.
        assert_eq!(running(&config, "a", at(500_000)).unwrap(), None);
        // It does not say when, so it could be the one.
        write(r#"{"pid":7,"sessionId":"a"}"#);
        assert_eq!(running(&config, "a", at(500_000)).unwrap(), Some(7));
        write("{");
        assert_eq!(running(&config, "a", at(1)).unwrap(), None);
        fs::remove_dir_all(config).unwrap();
    }
}
