//! Files that only an administrator can write. An agent can run `ono` too, so whatever
//! has to be the person's own decision is in one of these (RFD 0001, section 6).
use serde::de::DeserializeOwned;
use std::{
    collections::VecDeque,
    fs::{self, File, Metadata, OpenOptions},
    io::{self, ErrorKind, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, Path, PathBuf},
};

/// Where such a file is, and whose it has to be.
#[derive(Debug, Clone)]
pub struct AdminFile {
    file: PathBuf,
    owner: u32,
}

impl AdminFile {
    /// One file for each user, that only root can write. No option or variable of
    /// `ono` or onod changes this, or an agent could use it.
    pub fn of_this_machine(suffix: &str) -> Self {
        // SAFETY: geteuid has no preconditions.
        let user = unsafe { libc::geteuid() };
        Self::at(format!("/etc/ono-sendai/{user}{suffix}.json").into(), 0)
    }

    pub fn at(file: PathBuf, owner: u32) -> Self {
        Self { file, owner }
    }

    pub fn path(&self) -> &Path {
        &self.file
    }

    /// `PermissionDenied` if anyone else could have written it.
    pub fn read<T: DeserializeOwned>(&self) -> io::Result<T> {
        let mut text = String::new();
        self.open()?.read_to_string(&mut text)?;
        Ok(serde_json::from_str(&text)?)
    }

    /// The same. Whatever is read of it, nobody else can change that later either, nor put another file in its place.
    pub fn open(&self) -> io::Result<File> {
        // Whoever can write to the directory can put another file there.
        only_of(self.owner, self.file.parent().ok_or(ErrorKind::NotFound)?)?;
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&self.file)?;
        let found = file.metadata()?;
        if !found.is_file() || !is_only_of(self.owner, &found) {
            return Err(foreign());
        }
        Ok(file)
    }
}

fn is_only_of(owner: u32, found: &Metadata) -> bool {
    found.uid() == owner && found.mode() & 0o022 == 0
}

fn foreign() -> io::Error {
    let message = "not only an administrator can write to it or its directory";
    io::Error::new(ErrorKind::PermissionDenied, message)
}
/// And not that this user may not read it, which is an error with a number.
pub fn is_foreign(error: &io::Error) -> bool {
    error.kind() == ErrorKind::PermissionDenied && error.raw_os_error().is_none()
}

/// An error unless this is a directory, and no link to one, where only its owner can put, take away or rename anything.
pub fn only_of(owner: u32, directory: &Path) -> io::Result<()> {
    let found = fs::symlink_metadata(directory)?;
    if found.is_dir() && is_only_of(owner, &found) {
        return Ok(());
    }
    Err(foreign())
}

/// Of more links than this the system follows none either.
const MOST_LINKS: usize = 32;

fn parts(path: &Path) -> VecDeque<PathBuf> {
    path.components()
        .map(|part| part.as_os_str().into())
        .collect()
}

/// Only names beyond the directories already checked need a lookup.
fn next_check(at: &mut PathBuf, left: &mut VecDeque<PathBuf>) -> Option<PathBuf> {
    while let Some(part) = left.pop_front() {
        match part.components().next() {
            // A relative link target may begin with "./". It adds no level for ".." to leave.
            Some(Component::CurDir) => continue,
            Some(Component::ParentDir) => {
                at.pop();
            }
            // From the root again, if that is what the part is.
            _ => return Some(at.join(part)),
        }
    }
    None
}

/// Whether only root can change what this path leads to: the file, each directory on the way, and each link.
pub fn is_of_the_system(path: &Path) -> io::Result<bool> {
    if !path.is_absolute() {
        return Ok(false);
    }
    let mut left = parts(path);
    let mut at = PathBuf::new();
    let mut links = 0;
    while let Some(there) = next_check(&mut at, &mut left) {
        let found = fs::symlink_metadata(&there)?;
        if found.is_symlink() {
            // Its own mode means nothing. Whoever could exchange it would need the directory, which was looked at already.
            links += 1;
            if found.uid() != 0 || links > MOST_LINKS {
                return Ok(false);
            }
            let mut to = parts(&fs::read_link(&there)?);
            to.append(&mut left);
            left = to;
        } else if is_only_of(0, &found) && (left.is_empty() || found.is_dir()) {
            at = there;
        } else {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, os::unix::fs::symlink, process};

    #[test]
    fn a_relative_link_starting_with_dot_checks_the_target_in_the_parent() {
        let link = env::temp_dir().join(format!("onod-relative-{}", process::id()));
        symlink("./../tool", &link).unwrap();
        let target = fs::read_link(&link);
        fs::remove_file(&link).unwrap();
        let mut at = PathBuf::from("/tools/bin");
        let mut left = parts(&target.unwrap());
        assert_eq!(next_check(&mut at, &mut left), Some("/tools/tool".into()));
    }

    #[test]
    fn a_parent_after_a_dot_still_has_to_leave_a_directory() {
        assert!(is_of_the_system(Path::new("/usr/bin/./../bin/env")).unwrap());
        let through_a_file = is_of_the_system(Path::new("/usr/bin/env/./../env"));
        assert!(!matches!(through_a_file, Ok(true)), "{through_a_file:?}");
    }

    #[test]
    fn only_what_root_alone_can_change_is_of_the_system() {
        let is_of = |path: &str| is_of_the_system(Path::new(path)).unwrap();
        for path in ["/", "/bin/sh", "/usr/bin/env", "/usr/bin/../bin/env"] {
            assert!(is_of(path), "{path}");
        }
        assert!(!is_of("bin/sh"));
        let missing = is_of_the_system(Path::new("/no/such/shell")).unwrap_err();
        assert_eq!(missing.kind(), ErrorKind::NotFound);

        // A link of the user's leads to root's file only until the user changes it.
        let link = env::temp_dir().join(format!("onod-system-{}", process::id()));
        symlink("/bin/sh", &link).unwrap();
        let found = is_of_the_system(&link);
        fs::remove_file(&link).unwrap();
        assert!(!found.unwrap());
    }
}
