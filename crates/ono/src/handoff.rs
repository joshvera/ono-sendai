//! `ono handoff adapter`: a person says which program answers for a project, with an administrator's
//! word that it is a person (RFD 0016, section 10). onod runs that program without a sandbox. So this asks
//! onod for nothing, and there is no request for it that an agent could send.
use crate::{Outcome, admin, args::Args, config::State, settle::prompt::printable};
use ono_handoff::names::ProjectId;
use onod::{
    config::Config,
    handoff::adapter::{self, Approval, Approved, ProjectAdapters},
};
use std::{
    io::{self, ErrorKind, Write},
    path::Path,
    process::ExitCode,
    time::{SystemTime, UNIX_EPOCH},
};

const USAGE: &str = "\
usage: ono handoff adapter set PROJECT PATH [--no-sudo]
       ono handoff adapter remove PROJECT [--no-sudo]

A project's adapter is a program that says what only the project knows of its tasks:
whether a text is still what it was, whether work was begun, and whether a task is over.
onod runs it, without a sandbox, whenever an agent of the project calls `status` or
`pending`. PROJECT is the project's ID.

`set` copies the file at PATH, and onod runs only that copy. A new build changes nothing
until you set it again. `ono doctor` says whether the file has changed. The copy is alone in
a folder of onod's, so it has to be one file that needs no other beside it.

Both ask for an administrator's password, since an agent could run this too.

  --no-sudo   print the command that approves it, for another terminal, and exit with 2";

/// Nothing has changed yet, so a script does not take it for done.
const NEEDS_APPROVAL: u8 = 2;

/// What needs more than this user's files. Tests have their own.
pub trait Machine {
    /// Where an administrator writes the approvals, and onod looks for them.
    fn adapters(&self) -> ProjectAdapters;
    fn asks_for_a_password(&self) -> Result<bool, String>;
    fn as_administrator(&self, command: &[String]) -> Result<(), String>;
}

struct ThisMachine;

impl Machine for ThisMachine {
    fn adapters(&self) -> ProjectAdapters {
        ProjectAdapters::of_this_machine()
    }
    fn asks_for_a_password(&self) -> Result<bool, String> {
        admin::sudo_asks()
    }
    fn as_administrator(&self, command: &[String]) -> Result<(), String> {
        admin::sudo(command)
    }
}

pub fn run(mut args: Args) -> Outcome {
    if args.help(USAGE) {
        return Ok(ExitCode::SUCCESS);
    }
    let state = State::from(&mut args)?;
    let no_sudo = args.flag("--no-sudo");
    let words = args.rest()?;
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let id = |project: &str| ProjectId::try_from(project).map_err(|e| e.to_string());
    let out = &mut io::stdout();
    match words[..] {
        ["adapter", "set", project, path] => {
            let path = crate::args::absolute(path)?;
            set(&ThisMachine, &state, &id(project)?, &path, no_sudo, out)
        }
        ["adapter", "remove", project] => remove(&ThisMachine, &id(project)?, no_sudo, out),
        _ => Err(USAGE.into()),
    }
}

/// Copies the program, shows what it is, and has an administrator approve just that.
pub fn set(
    machine: &impl Machine,
    state: &State,
    project: &ProjectId,
    path: &Path,
    no_sudo: bool,
    out: &mut impl Write,
) -> Outcome {
    let name = path.to_str().ok_or("the path is not valid UTF-8")?;
    let shown = printable(name);
    let sha256 =
        adapter::keep(&state.0, project, path).map_err(|error| format!("{shown}: {error}"))?;
    say(
        out,
        &format!(
            "This program is to answer for a project. onod runs it without a sandbox:\n\n{}\n",
            describe(project, name, sha256.as_str())
        ),
    )?;
    if !state.load()?.handoffs.contains_key(project) {
        say(
            out,
            "Nobody has said yet where this project has its records, and without them nothing is asked. \
             That is in onod's config.json, under `handoffs`.\n",
        )?;
    }
    let approval = Approval {
        project: project.clone(),
        adapter: Some(Approved {
            path: name.to_owned(),
            sha256,
            at: now()?,
        }),
    };
    let done = "Set. onod asks this copy from the next call on.";
    approve(machine, &approval, done, no_sudo, out)
}

/// Takes the approval back. The copies stay, and nothing runs them.
pub fn remove(
    machine: &impl Machine,
    project: &ProjectId,
    no_sudo: bool,
    out: &mut impl Write,
) -> Outcome {
    match machine.adapters().approved(project) {
        Ok(None) => {
            say(out, "This project has no adapter.")?;
            return Ok(ExitCode::SUCCESS);
        }
        Ok(Some(Approved { path, sha256, .. })) => {
            let what = describe(project, &path, sha256.as_str());
            say(
                out,
                &format!("This program is to answer for its project no more:\n\n{what}\n"),
            )?;
        }
        // It counts for nothing already, and a new one mends that.
        Err(error) => say(
            out,
            &format!("The approval for {project} cannot be used: {error}\n"),
        )?,
    }
    let approval = Approval {
        project: project.clone(),
        adapter: None,
    };
    let done = "Removed. Whatever only the project knows is unknown from now on.";
    approve(machine, &approval, done, no_sudo, out)
}

fn approve(
    machine: &impl Machine,
    approval: &Approval,
    done: &str,
    no_sudo: bool,
    out: &mut impl Write,
) -> Outcome {
    if !machine.asks_for_a_password()? {
        return Err(
            "sudo asks for no password here, so any agent could do this in your place. \
             Nothing was changed"
                .into(),
        );
    }
    let adapters = machine.adapters();
    let file = adapters.file(&approval.project);
    let text = serde_json::to_string(approval).map_err(|e| e.to_string())?;
    let command = admin::write(&[(&file, text)])?;
    if no_sudo {
        say(
            out,
            &format!(
                "Nothing has changed yet. It does once an administrator has run this:\n\nsudo -k {}",
                admin::quoted(&command)
            ),
        )?;
        return Ok(ExitCode::from(NEEDS_APPROVAL));
    }
    say(out, "An administrator's password approves this.")?;
    machine.as_administrator(&command).map_err(|e| {
        format!(
            "{e}\nWithout a terminal for the password, --no-sudo prints the command for another one"
        )
    })?;
    match adapters.approved(&approval.project) {
        Ok(found) if found == approval.adapter => {
            say(out, done)?;
            Ok(ExitCode::SUCCESS)
        }
        Ok(_) => Err("another approval was written meanwhile: look with `ono doctor`".into()),
        Err(error) => Err(format!("the approval cannot be used: {error}")),
    }
}

fn describe(project: &ProjectId, path: &str, sha256: &str) -> String {
    let path = printable(path);
    format!("  project  {project}\n  path     {path}\n  sha256   {sha256}")
}

fn say(out: &mut impl Write, text: &str) -> Result<(), String> {
    writeln!(out, "{text}").map_err(|e| e.to_string())
}

fn now() -> Result<u64, String> {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?;
    u64::try_from(since.as_millis()).map_err(|e| e.to_string())
}

/// For `ono doctor`: every project with records, and whether its adapter is what a person approved. Only
/// this looks at the file that was copied. onod never does.
pub fn checks(state: &State, config: &Config, adapters: &ProjectAdapters) -> Vec<(String, bool)> {
    let of = |project: &ProjectId| -> (String, bool) {
        let approved = match adapters.approved(project) {
            Ok(Some(approved)) => approved,
            Ok(None) => return ("none is set, so its tasks stay held".into(), true),
            Err(error) => return (format!("its approval cannot be used: {error}"), false),
        };
        if let Err(why) = adapter::check(&state.0, project, &approved.sha256) {
            return (why.to_string(), false);
        }
        let path = printable(&approved.path);
        match adapter::digest(Path::new(&approved.path)) {
            Ok(found) if found == approved.sha256 => {
                (format!("onod runs a copy of {path}, sha256 {found}"), true)
            }
            Ok(_) => (
                format!(
                    "{path} has changed since it was approved. onod still runs the copy of then: \
                     `ono handoff adapter set {project} PATH` takes the new one"
                ),
                false,
            ),
            Err(error) if error.kind() == ErrorKind::NotFound => (
                format!("onod runs a copy of {path}, which is not there any more"),
                true,
            ),
            Err(error) => (
                format!("onod runs a copy of {path}, which cannot be read now: {error}"),
                true,
            ),
        }
    };
    let projects = config.handoffs.keys();
    projects
        .map(|project| {
            let (line, is_good) = of(project);
            (format!("handoff adapter of {project}: {line}"), is_good)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::RefCell,
        fs,
        os::unix::fs::MetadataExt,
        path::PathBuf,
        process::{self, Command},
        sync::atomic::{AtomicU32, Ordering},
    };

    /// The administrator is this user, in a folder of the test. `sudo` never runs.
    struct Played {
        root: PathBuf,
        asks: bool,
        agrees: bool,
        ran: RefCell<Vec<Vec<String>>>,
    }

    impl Machine for Played {
        fn adapters(&self) -> ProjectAdapters {
            let owner = fs::metadata(&self.root).unwrap().uid();
            ProjectAdapters::at(self.root.join("etc"), owner)
        }
        fn asks_for_a_password(&self) -> Result<bool, String> {
            Ok(self.asks)
        }
        fn as_administrator(&self, command: &[String]) -> Result<(), String> {
            self.ran.borrow_mut().push(command.to_vec());
            if !self.agrees {
                return Err("no administrator approved it, so nothing was changed".into());
            }
            let status = Command::new(&command[0]).args(&command[1..]).status();
            assert!(status.unwrap().success());
            Ok(())
        }
    }

    impl Played {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!("ono-handoff-{}-{n}", process::id()));
            fs::create_dir(&root).unwrap();
            let root = root.canonicalize().unwrap();
            Self {
                root,
                asks: true,
                agrees: true,
                ran: RefCell::default(),
            }
        }
        fn state(&self) -> State {
            State(self.root.join("state"))
        }
        fn program(&self, text: &str) -> PathBuf {
            let path = self.root.join("program");
            fs::write(&path, format!("#!/bin/sh\n{text}\n")).unwrap();
            path
        }
        fn set(&self, path: &Path, no_sudo: bool) -> (Result<ExitCode, String>, String) {
            let mut out = vec![];
            let done = set(self, &self.state(), &project(), path, no_sudo, &mut out);
            (done, String::from_utf8(out).unwrap())
        }
        fn remove(&self, no_sudo: bool) -> (Result<ExitCode, String>, String) {
            let mut out = vec![];
            let done = remove(self, &project(), no_sudo, &mut out);
            (done, String::from_utf8(out).unwrap())
        }
        fn approved(&self) -> Option<Approved> {
            self.adapters().approved(&project()).unwrap()
        }
        fn check(&self) -> (String, bool) {
            let mut config = Config::default();
            let store = self.root.join("records.git");
            config.handoffs.insert(project(), store);
            let mut found = checks(&self.state(), &config, &self.adapters());
            assert_eq!(found.len(), 1);
            found.remove(0)
        }
    }

    impl Drop for Played {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn project() -> ProjectId {
        ProjectId::try_from("Some.Project.0").unwrap()
    }

    #[test]
    fn a_person_sees_the_program_that_the_password_approves_and_onod_then_accepts_it() {
        let _turn = crate::alone();
        let machine = Played::new();
        let path = machine.program("exit 0");
        let (done, said) = machine.set(&path, false);
        assert_eq!(done, Ok(ExitCode::SUCCESS));
        let approved = machine.approved().unwrap();
        assert_eq!(approved.path, path.to_str().unwrap());
        assert_eq!(approved.sha256, adapter::digest(&path).unwrap());
        for shown in [project().as_str(), &approved.path, approved.sha256.as_str()] {
            assert!(said.contains(shown), "{said}");
        }
        assert!(adapter::check(&machine.state().0, &project(), &approved.sha256).is_ok());

        let (done, said) = machine.remove(false);
        assert_eq!(done, Ok(ExitCode::SUCCESS));
        assert!(said.contains(approved.sha256.as_str()), "{said}");
        assert_eq!(machine.approved(), None);
        // There is nothing left to take back, so nobody is asked.
        assert_eq!(machine.remove(false).0, Ok(ExitCode::SUCCESS));
        assert_eq!(machine.ran.borrow().len(), 2);
    }

    #[test]
    fn nothing_is_approved_or_taken_back_where_sudo_asks_for_no_password() {
        let _turn = crate::alone();
        let mut machine = Played::new();
        let path = machine.program("exit 0");
        machine.asks = false;
        for no_sudo in [false, true] {
            let (done, said) = machine.set(&path, no_sudo);
            assert!(done.unwrap_err().contains("asks for no password"));
            assert!(!said.contains("sudo -k"), "{said}");
        }
        assert_eq!(machine.approved(), None);

        machine.asks = true;
        assert!(machine.set(&path, false).0.is_ok());
        machine.asks = false;
        for no_sudo in [false, true] {
            assert!(machine.remove(no_sudo).0.is_err());
        }
        assert!(machine.approved().is_some());
        assert_eq!(machine.ran.borrow().len(), 1);
    }

    #[test]
    fn a_password_that_is_not_given_leaves_the_program_of_before() {
        let _turn = crate::alone();
        let mut machine = Played::new();
        assert!(machine.set(&machine.program("exit 0"), false).0.is_ok());
        let before = machine.approved();
        machine.agrees = false;
        assert!(machine.set(&machine.program("exit 1"), false).0.is_err());
        assert!(machine.remove(false).0.is_err());
        assert_eq!(machine.approved(), before);
    }

    #[test]
    fn the_command_for_another_terminal_approves_the_copy_that_was_shown() {
        let _turn = crate::alone();
        let machine = Played::new();
        let path = machine.program("exit 0");
        let shown = adapter::digest(&path).unwrap();
        let (done, said) = machine.set(&path, true);
        assert_eq!(done, Ok(ExitCode::from(NEEDS_APPROVAL)));
        assert_eq!(machine.approved(), None);
        assert!(machine.ran.borrow().is_empty());
        // Somebody builds it anew before the person pastes the line.
        machine.program("exit 1");
        let line = said.lines().find_map(|l| l.strip_prefix("sudo -k "));
        let status = Command::new("/bin/sh").args(["-c", line.unwrap()]).status();
        assert!(status.unwrap().success());
        assert_eq!(machine.approved().unwrap().sha256, shown);
    }

    #[test]
    fn a_path_cannot_change_what_a_person_reads() {
        let _turn = crate::alone();
        let machine = Played::new();
        let path = machine.root.join("good\u{1b}[2K\rother\u{202e}");
        fs::write(&path, "#!/bin/sh\n").unwrap();
        let (_, said) = machine.set(&path, false);
        assert!(!said.contains(['\u{1b}', '\r', '\u{202e}']), "{said:?}");
    }

    #[test]
    fn doctor_says_when_the_file_has_changed_and_when_the_copy_is_damaged() {
        let _turn = crate::alone();
        let machine = Played::new();
        assert!(machine.check().1);
        let path = machine.program("exit 0");
        assert!(machine.set(&path, false).0.is_ok());
        let (line, is_good) = machine.check();
        assert!(is_good && line.contains("onod runs a copy"), "{line}");

        machine.program("exit 1");
        let (line, is_good) = machine.check();
        assert!(!is_good && line.contains("has changed"), "{line}");
        fs::remove_file(&path).unwrap();
        let (line, is_good) = machine.check();
        assert!(is_good && line.contains("not there any more"), "{line}");

        let sha256 = machine.approved().unwrap().sha256;
        fs::remove_file(adapter::copy(&machine.state().0, &project(), &sha256)).unwrap();
        assert!(!machine.check().1);

        fs::write(machine.adapters().file(&project()), "{}").unwrap();
        let (line, is_good) = machine.check();
        assert!(!is_good && line.contains("cannot be used"), "{line}");
    }
}
