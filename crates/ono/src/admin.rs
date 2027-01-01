//! What needs an administrator's password: writing the files that decide for the person.
use std::{
    io::{self, Write},
    path::Path,
    process::{Command, Stdio},
};

/// What `sudo` runs. It can have a rule for one program alone.
const SHELL: &str = "/bin/sh";

// What follows runs as root, and nothing else does: no file that an agent could replace. Each part ends the whole if it fails.

/// `ours DIRECTORY` makes it, and refuses one that others can write to.
const OURS: &str = r#"umask 022 && ours() { /bin/mkdir -p "$1" && if [ -L "$1" ] || [ ! -O "$1" ] || [ -n "$(/usr/bin/find "$1" -prune \( -perm -020 -o -perm -002 \))" ]; then echo "$1 is not a directory that only an administrator can write to" >&2; exit 1; fi; } && ours "$1" && directory=$1 && shift"#;

/// Only the temporary file of this invocation. Clear its name after each successful rename.
const CLEANUP: &str = r#"new= && trap 'if [ -n "$new" ]; then /bin/rm -f "$new"; fi' 0 && trap 'exit 1' HUP INT TERM"#;

/// Its arguments are where the program goes, its digest, and how many bytes it can have. It comes from the standard input, so root
/// opens no file that a user has named. It is looked at only once it is where no user can change it.
const KEEP: &str = r#"folder=${1%/*} && ours "$folder" && new=$(/usr/bin/mktemp "$folder/.new.XXXXXX") && /usr/bin/head -c "$3" >"$new" && sum=$(exec <"$new"; for sha in /sbin/sha256sum /usr/bin/sha256sum; do [ ! -x "$sha" ] || exec "$sha"; done; exec /usr/bin/shasum -a 256) && if [ "${sum%% *}" != "$2" ]; then echo "this is not the program that was shown, so nothing was changed" >&2; exit 1; fi && /bin/chmod 555 "$new" && [ ! -d "$1" ] && /bin/mv -f "$new" "$1" && shift 3 && new="#;

/// Its arguments are for each file in the directory a name and what goes into it.
const WRITE: &str = r#"while [ "$#" -gt 1 ]; do new=$(/usr/bin/mktemp "$directory/.new.XXXXXX") && printf '%s\n' "$2" >"$new" && /bin/chmod 644 "$new" && [ ! -d "$directory/$1" ] && /bin/mv -f "$new" "$directory/$1" || exit 1; new=; shift 2; done"#;

const UNUSABLE: &str = "the administrator's files have no usable place";

/// The command that writes these files, for `sudo`. All have to be in one directory.
pub fn write(files: &[(&Path, String)]) -> Result<Vec<String>, String> {
    let (directory, files) = names(files)?;
    let script = format!("{OURS} && {CLEANUP} && {WRITE}");
    Ok([command(script, directory), files].concat())
}

/// The command that keeps a program as `copy`, if its standard input has the bytes with this digest, and only then writes the file. The
/// folder of the copy is one in the directory of the file, so nobody else can exchange it either.
pub fn keep(
    copy: &Path,
    sha256: &str,
    most: u64,
    file: (&Path, String),
) -> Result<Vec<String>, String> {
    let (directory, files) = names(&[file])?;
    let copy = copy.to_str().ok_or(UNUSABLE)?;
    let script = format!("{OURS} && {CLEANUP} && {KEEP} && {WRITE}");
    let program = [copy.into(), sha256.into(), most.to_string()].to_vec();
    Ok([command(script, directory), program, files].concat())
}

fn command(script: String, directory: String) -> Vec<String> {
    vec![SHELL.into(), "-c".into(), script, "ono".into(), directory]
}

/// The directory, and then a name and a text for each file.
fn names(files: &[(&Path, String)]) -> Result<(String, Vec<String>), String> {
    let directory = files.first().and_then(|(file, _)| file.parent());
    let mut words = vec![];
    for (file, text) in files {
        if file.parent() != directory {
            return Err(UNUSABLE.into());
        }
        let name = file.file_name().and_then(|name| name.to_str());
        words.push(name.ok_or(UNUSABLE)?.into());
        words.push(text.clone());
    }
    let directory = directory.and_then(Path::to_str).ok_or(UNUSABLE)?;
    Ok((directory.into(), words))
}

/// `-k` asks for the password even if somebody gave it a minute ago.
pub fn sudo(command: &[String]) -> Result<(), String> {
    run(sudo_of(command).stdin(Stdio::inherit()), &[])
}

/// The command gets `input`. `sudo` itself reads the password from the terminal.
pub fn sudo_with(command: &[String], input: &[u8]) -> Result<(), String> {
    run(sudo_of(command).stdin(Stdio::piped()), input)
}

fn sudo_of(command: &[String]) -> Command {
    let mut sudo = Command::new("/usr/bin/sudo");
    sudo.arg("-k").args(command);
    sudo
}

/// Also for tests, in which nothing is `sudo`.
pub fn run(command: &mut Command, input: &[u8]) -> Result<(), String> {
    let failed = |e: io::Error| format!("sudo: {e}");
    let mut child = command.spawn().map_err(failed)?;
    if let Some(mut stdin) = child.stdin.take() {
        // Whoever ends before it has read all of it says so by how it ends.
        let _ = stdin.write_all(input);
    }
    if child.wait().map_err(failed)?.success() {
        return Ok(());
    }
    Err("no administrator approved it, so nothing was changed".into())
}

/// Where `sudo` asks for nothing, an agent could approve anything. This only asks about what
/// `write` runs. There can be a rule for another program that writes files.
pub fn sudo_asks() -> Result<bool, String> {
    let status = Command::new("/usr/bin/sudo")
        .args(["-k", "-n", SHELL, "-c", ":"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("sudo: {e}"))?;
    Ok(!status.success())
}

/// As a person can paste it.
pub fn quoted(command: &[String]) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-".contains(c);
    let words = command.iter().map(|word| {
        if !word.is_empty() && word.chars().all(plain) {
            word.clone()
        } else {
            format!("'{}'", word.replace('\'', r"'\''"))
        }
    });
    words.collect::<Vec<_>>().join(" ")
}
