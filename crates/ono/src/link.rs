//! `ono link`: which worker this machine belongs to, with an administrator's word
//! that a person wants it so.
use crate::{Outcome, admin, args::Args, config::State};
use onod::worker::link::{Approval, Approvals, HostName, Link, Token, WorkerUrl};
use std::{
    io::{IsTerminal, Read},
    path::Path,
    process::ExitCode,
};

const USAGE: &str = "\
usage: ono link --worker URL --host NAME [--no-sudo]   with the token on stdin
       ono link --remove

Links this machine to an ono-worker. onod connects on its own from then on, and
`ono daemon status` says how that goes. `pnpm --filter ono-worker token ACCOUNT
host NAME` prints a token, which can be piped into this.

Asks for an administrator's password, since an agent could run this too. Only the
worker's address, the host's name and the token's hash are written as root. onod
connects nowhere else.

  --no-sudo   store the link and print the command that approves it

Agents that the worker opens get the PATH of the shell that this is run in.

Agents' transcripts can be read through the worker unless you turn that off. This
says who can read them, and how to change it.";

pub fn run(args: Args) -> Outcome {
    run_with(args, &Approvals::of_this_machine())
}

pub(crate) fn run_with(mut args: Args, approvals: &Approvals) -> Outcome {
    if args.help(USAGE) {
        return Ok(ExitCode::SUCCESS);
    }
    let state = State::from(&mut args)?;
    if args.flag("--remove") {
        args.done()?;
        let removed = Link::remove(&state.0).map_err(|e| e.to_string())?;
        println!(
            "{}",
            if removed {
                "removed the link"
            } else {
                "there was no link"
            }
        );
        return Ok(ExitCode::SUCCESS);
    }
    let worker = args.option("--worker")?.ok_or(USAGE)?;
    let host = args.option("--host")?.ok_or(USAGE)?;
    let no_sudo = args.flag("--no-sudo");
    args.done()?;
    let link = Link {
        worker: WorkerUrl::try_from(worker)?,
        host: HostName::try_from(host)?,
        token: token()?,
    };
    let message = store(&state, link, no_sudo, approvals, admin::sudo_asks()?)?;
    println!("{message}");
    Ok(ExitCode::SUCCESS)
}

fn store(
    state: &State,
    link: Link,
    no_sudo: bool,
    approvals: &Approvals,
    sudo_asks: bool,
) -> Result<String, String> {
    // An agent could have written an earlier approval too.
    if !sudo_asks {
        return Err("sudo asks for no password here, so any agent could link this machine. Nothing was changed".into());
    }
    let approve = approval(&link, approvals.file())?;
    if !no_sudo && !approvals.allow(&link) {
        println!("Linking this machine to {} as {}.", link.worker, link.host);
        admin::sudo(&approve)?;
        if !approvals.allow(&link) {
            return Err("the approval cannot be used, so nothing was changed".into());
        }
    }
    let (mut config, revision) = state.edit()?;
    config.path = std::env::var("PATH").ok();
    link.save(&state.0)
        .map_err(|e| format!("{}: {e}", state.0.display()))?;
    revision.save(&config)?;
    let result = if no_sudo && !approvals.allow(&link) {
        format!(
            "Stored. onod uses the link once an administrator has run this:\n\nsudo -k {}",
            admin::quoted(&approve)
        )
    } else {
        "Linked. `ono daemon status` says whether onod is connected.".into()
    };
    Ok(format!("{}\n{result}", state.transcripts()))
}

/// Not an argument or a variable, which other programs of this user could see.
fn token() -> Result<Token, String> {
    let mut stdin = std::io::stdin();
    if stdin.is_terminal() {
        return Err("pipe the token into `ono link`, so that no screen or history has it".into());
    }
    let mut text = String::new();
    stdin
        .read_to_string(&mut text)
        .map_err(|_| "the token on stdin cannot be read")?;
    Token::try_from(text.trim().to_owned())
}

/// The command that writes the approval down, for `sudo`.
fn approval(link: &Link, file: &Path) -> Result<Vec<String>, String> {
    let text = serde_json::to_string(&Approval::from(link)).map_err(|e| e.to_string())?;
    admin::write(&[(file, text)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{MetadataExt, PermissionsExt},
        process::Command,
    };

    fn example() -> Link {
        Link {
            worker: WorkerUrl::try_from("https://ono.test".to_owned()).unwrap(),
            host: HostName::try_from("mac".to_owned()).unwrap(),
            token: Token::try_from("t".repeat(43)).unwrap(),
        }
    }

    #[test]
    fn passwordless_sudo_refuses_even_an_earlier_approval_or_printed_command() {
        let _turn = crate::alone();
        let root = std::env::temp_dir().join(format!("ono-password-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let state = State(root.join("state"));
        let file = root.join("approval.json");
        let approvals = Approvals::at(file.clone(), fs::metadata(&root).unwrap().uid());
        let printed = store(&state, example(), true, &approvals, false);
        let words = approval(&example(), &file).unwrap();
        assert!(
            Command::new(&words[0])
                .args(&words[1..])
                .status()
                .unwrap()
                .success()
        );
        assert!(approvals.allow(&example()));
        let earlier = store(&state, example(), false, &approvals, false);
        let changed = state.0.exists();
        fs::remove_dir_all(root).unwrap();
        for outcome in [printed, earlier] {
            assert!(outcome.is_err_and(|e| e.contains("asks for no password")));
        }
        assert!(!changed);
    }

    #[test]
    fn link_preserves_and_reports_who_can_read_transcripts() {
        use onod::config::HistoryExport;
        fn line(said: &str, start: &str) -> String {
            let found = said.lines().find(|line| line.trim().starts_with(start));
            found
                .unwrap_or_else(|| panic!("{start}: {said}"))
                .to_owned()
        }

        let _turn = crate::alone();
        let root = std::env::temp_dir().join(format!("ono-readers-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let state = State(root.join("state"));
        let approvals = Approvals::at(
            root.join("approval.json"),
            fs::metadata(&root).unwrap().uid(),
        );
        let config = onod::config::file(&state.0);
        let link = || store(&state, example(), true, &approvals, true).unwrap();
        let said = link();
        assert!(line(&said, "viewer:").contains(" on "), "{said}");
        let mcp = line(&said, "mcp:");
        assert!(
            mcp.contains(" on ") && mcp.contains("every agent"),
            "{said}"
        );
        assert!(said.contains(config.to_str().unwrap()), "{said}");
        let key = line(&said, "\"history\"");
        fs::write(&config, format!("{{{key}}}")).unwrap();
        assert_eq!(
            HistoryExport::load(&state.0),
            HistoryExport {
                viewer: false,
                mcp: false
            }
        );
        for (viewer, mcp) in [(false, false), (true, false), (false, true)] {
            let (mut before, revision) = state.edit().unwrap();
            before.history = Some(HistoryExport { viewer, mcp });
            revision.save(&before).unwrap();
            let said = link();
            assert_eq!(state.load().unwrap().history, before.history);
            for (reader, is_on) in [("viewer:", viewer), ("mcp:", mcp)] {
                let word = if is_on { " on " } else { " off " };
                assert!(line(&said, reader).contains(word), "{said}");
            }
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_command_for_an_administrator_writes_an_approval_that_onod_accepts() {
        let _turn = crate::alone();
        let root = std::env::temp_dir().join(format!("ono-approve-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let file = root.join("it's here/501.json");
        // Run as this user, who then has to be the owner.
        let approvals = Approvals::at(file.clone(), fs::metadata(&root).unwrap().uid());
        let link = |host: &str| Link {
            host: HostName::try_from(host.to_owned()).unwrap(),
            ..example()
        };
        for host in ["mac", "linux"] {
            let link = link(host);
            assert!(!approvals.allow(&link));
            // As a person pastes it.
            let words = approval(&link, &file).unwrap();
            let line = admin::quoted(&words);
            let status = Command::new("/bin/sh").arg("-c").arg(line).status();
            assert!(status.unwrap().success());
            assert!(approvals.allow(&link));
        }
        // Not into a directory where others could replace it.
        let directory = file.parent().unwrap();
        let alias = root.join("alias");
        std::os::unix::fs::symlink(directory, &alias).unwrap();
        let open = root.join("open");
        fs::create_dir(&open).unwrap();
        fs::set_permissions(&open, fs::Permissions::from_mode(0o775)).unwrap();
        for bad in [&alias, &open] {
            let words = approval(&link("mac"), &bad.join("new.json")).unwrap();
            let output = Command::new(&words[0]).args(&words[1..]).output();
            let output = output.unwrap();
            let said = String::from_utf8(output.stderr).unwrap();
            assert!(
                !output.status.success() && said.contains("only an administrator"),
                "{said}"
            );
            assert!(!bad.join("new.json").exists());
        }
        let left = fs::read_dir(file.parent().unwrap()).unwrap().count();
        assert_eq!(left, 1);
        fs::remove_dir_all(root).unwrap();
    }
}
