//! One ref per local inbox entry or staged request, outside published record history.
//! The same digest can always be written again, even if the previous blob
//! cannot be unpacked. Only the entry or request inside has that digest.
use crate::git::{GitStore, trouble};
use crate::inbox::Entry;
use crate::names::{Digest, ProjectId};
use crate::store::{Damage, Request, Trouble};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub const NAMESPACE: &str = "refs/ono-inbox/v1/";

pub fn ref_of(project: &ProjectId, digest: &Digest) -> String {
    format!("{NAMESPACE}{}/{digest}", project.as_file_name())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Blob {
    // Vary the Git object name on repair. hash-object -w will happily reuse
    // a damaged object. No ordering, uniqueness or trust in the clock is needed.
    copy: u128,
    entry: Entry,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Staged {
    copy: u128,
    request: Request,
}

fn copy_number() -> Result<u128, Trouble> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(unavailable)?
        .as_nanos())
}

impl GitStore {
    /// All locally present names, including damaged entries. Being listed
    /// here says nothing about which entries count or in what order.
    pub fn entry_digests(&self, project: &ProjectId) -> Result<Vec<Digest>, Trouble> {
        let prefix = format!("{NAMESPACE}{}/", project.as_file_name());
        self.names(&prefix)
            .map_err(Trouble::Unavailable)?
            .into_iter()
            .map(|name| {
                name.strip_prefix(&prefix)
                    .and_then(|s| Digest::try_from(s).ok())
                    .ok_or_else(|| Trouble::Unavailable(format!("invalid inbox ref {name}")))
            })
            .collect()
    }

    /// A missing or damaged entry concerns only this digest. In particular,
    /// a ref pointing to another intact blob is not evidence for this one.
    pub fn entry(&self, project: &ProjectId, digest: &Digest) -> Result<Entry, Trouble> {
        let name = ref_of(project, digest);
        let bytes = self.blob(&name)?;
        let blob: Blob = serde_json::from_slice(&bytes).map_err(|e| broken(e.to_string()))?;
        let entry = blob.entry;
        let actual = entry.digest().map_err(unavailable)?;
        if &actual != digest || &entry.request().project != project {
            return Err(broken(format!("wrong entry at {name}")));
        }
        Ok(entry)
    }

    /// The caller can propose the digest to ono-otp only after this succeeds.
    /// A repeat leaves an intact entry alone, even if somebody holds its lock.
    pub fn store_entry(&self, entry: &Entry) -> Result<Digest, Trouble> {
        let project = &entry.request().project;
        let digest = entry.digest().map_err(unavailable)?;
        let name = ref_of(project, &digest);
        match self.entry(project, &digest) {
            Ok(found) if &found == entry => return Ok(digest),
            Ok(_) => return Err(broken(format!("conflicting entry at {name}"))),
            Err(Trouble::Nothing | Trouble::Broken { .. }) => {}
            Err(other) => return Err(other),
        }
        self.check_way(&name)
            .map_err(|failure| trouble(failure, None))?;
        let copy = copy_number()?;
        let bytes = serde_json::to_vec(&Blob {
            copy,
            entry: entry.clone(),
        })
        .map_err(unavailable)?;
        self.put_blob(&name, &bytes)?;
        if &self.entry(project, &digest)? != entry {
            return Err(broken(format!("entry changed at {name}")));
        }
        Ok(digest)
    }

    /// A durable request is not a published revision. Keep even refused
    /// requests, since an earlier copy can still be in flight.
    pub fn stage(&self, request: &Request) -> Result<Digest, Trouble> {
        let bytes = crate::record::stored(request).map_err(unavailable)?;
        let digest = Digest::of(&bytes);
        let name = request_ref(&digest);
        match self.staged(&digest) {
            Ok(found) if &found == request => return Ok(digest),
            Ok(_) => return Err(broken(format!("conflicting request at {name}"))),
            Err(Trouble::Nothing | Trouble::Broken { .. }) => {}
            Err(other) => return Err(other),
        }
        self.check_way(&name)
            .map_err(|failure| trouble(failure, None))?;
        let bytes = serde_json::to_vec(&Staged {
            copy: copy_number()?,
            request: request.clone(),
        })
        .map_err(unavailable)?;
        self.put_blob(&name, &bytes)?;
        if self.staged(&digest)? != *request {
            return Err(broken(format!("request changed at {name}")));
        }
        Ok(digest)
    }

    pub fn staged(&self, digest: &Digest) -> Result<Request, Trouble> {
        let bytes = self.blob(&request_ref(digest))?;
        // A request staged before envelopes were introduced can still be in flight.
        if &Digest::of(&bytes) == digest {
            return serde_json::from_slice(&bytes).map_err(|e| broken(e.to_string()));
        }
        let blob: Staged = serde_json::from_slice(&bytes).map_err(|e| broken(e.to_string()))?;
        let canonical = crate::record::stored(&blob.request).map_err(unavailable)?;
        if &Digest::of(&canonical) != digest {
            return Err(broken("wrong request digest".into()));
        }
        Ok(blob.request)
    }

    fn blob(&self, name: &str) -> Result<Vec<u8>, Trouble> {
        let id = self.tip(name)?.ok_or(Trouble::Nothing)?;
        let object = self
            .git
            .run(&["cat-file", "blob", &id], b"")
            .map_err(Trouble::Unavailable)?;
        if object.code != 0 || !object.stderr.is_empty() {
            return Err(broken(object.reason()));
        }
        // cat-file alone does not check that the object still has its own ID.
        let computed = self
            .git
            .run(&["hash-object", "--stdin"], &object.stdout)
            .and_then(|end| end.text())
            .map_err(Trouble::Unavailable)?;
        if computed.trim_end() != id {
            return Err(broken(format!("wrong contents for {id}")));
        }
        Ok(object.stdout)
    }

    fn put_blob(&self, name: &str, bytes: &[u8]) -> Result<(), Trouble> {
        let id = self.write("blob", bytes).map_err(Trouble::Unavailable)?;
        let fanout = id
            .get(..2)
            .ok_or_else(|| broken("no Git object name".into()))?;
        self.sync_dirs(&self.git.dir().join("objects").join(fanout))
            .map_err(unavailable)?;
        let path = self.git.dir().join(name);
        let updated = self
            .git
            .run(&["update-ref", "--no-deref", name, &id], b"")
            .and_then(|end| end.text());
        if let Err(reason) = updated {
            // update-ref refuses a malformed loose ref. Do not replace a lock,
            // a link, or any part of Git's packed list.
            if !matches!(self.tip(name), Err(Trouble::Broken { .. })) {
                return Err(Trouble::Unavailable(reason));
            }
            replace_broken_ref(&path, &id).map_err(unavailable)?;
        }
        if let Some(parent) = path.parent() {
            self.sync_dirs(parent).map_err(unavailable)?;
        }
        Ok(())
    }

    // Git syncs the files. Also persist the names, including newly made directories.
    fn sync_dirs(&self, dir: &Path) -> io::Result<()> {
        for parent in dir.ancestors() {
            File::open(parent)?.sync_all()?;
            if parent == self.git.dir() {
                break;
            }
        }
        Ok(())
    }
}

pub fn request_ref(digest: &Digest) -> String {
    format!("refs/ono-requests/v1/{digest}")
}

fn replace_broken_ref(path: &Path, id: &str) -> io::Result<()> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(io::Error::other("not a loose ref"));
    }
    let lock = path.with_extension("lock");
    let mut file = File::create_new(&lock)?;
    let result = (|| {
        writeln!(file, "{id}")?;
        file.sync_all()?;
        fs::rename(&lock, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(lock);
    }
    result
}

fn unavailable(error: impl ToString) -> Trouble {
    Trouble::Unavailable(error.to_string())
}

fn broken(reason: String) -> Trouble {
    Trouble::Broken {
        at: None,
        why: Damage::Corrupt(reason),
    }
}
