mod launch;
use recalld::{
    Result,
    service::{self, Reply, Request},
};
use std::{
    env,
    io::{self, Write},
    path::PathBuf,
};

const USAGE: &str = "usage: recalld [install | uninstall | status | forget <session> | redact]";

fn main() -> Result<()> {
    let home = PathBuf::from(env::var_os("HOME").ok_or("HOME is not set")?);
    let args: Vec<_> = env::args().skip(1).collect();
    let ask = |request| service::ask(&home, request, launch::start);
    match args.as_slice() {
        [] => return service::run(&home),
        [cmd] if cmd == "install" => {
            println!(
                "The record keeps local copies even after the original transcripts are deleted. Only recalld forget removes them."
            );
            launch::install(&home)?;
        }
        [cmd] if cmd == "uninstall" => {
            launch::uninstall(&home)?;
            println!("Removed the LaunchAgent. The local record remains.");
        }
        [cmd] if cmd == "status" => {
            let Reply::Status(status) = ask(Request::Status)? else {
                return Err("expected status".into());
            };
            println!("{}", serde_json::to_string_pretty(&status)?);
        }
        [cmd] if cmd == "redact" => {
            let Reply::Redacted(count) = ask(Request::Redact)? else {
                return Err("expected redaction result".into());
            };
            println!("Redaction complete. {count} lines changed.");
        }
        [cmd, name] if cmd == "forget" => {
            let Reply::Preview(family) = ask(Request::Preview(name.clone()))? else {
                return Err("expected session details".into());
            };
            if !family.recorded {
                println!(
                    "The requested session is not in the record. It will be blocked from future copies."
                );
            }
            println!("Forget the whole family, including future subagents of these sessions?");
            for name in family.names {
                println!("  {name}");
            }
            println!("Harness files, copies in other sessions, and backups will remain.");
            for path in family.paths {
                println!("  {path:?}");
            }
            print!("Type yes to forget this family. ");
            io::stdout().flush()?;
            let mut answer = String::new();
            io::stdin().read_line(&mut answer)?;
            if answer.trim() != "yes" {
                println!("Cancelled.");
                return Ok(());
            }
            let Reply::Forgotten = ask(Request::Forget(name.clone()))? else {
                return Err("expected deletion result".into());
            };
            println!("Forgot the family and emptied the record log.");
        }
        [flag] if matches!(flag.as_str(), "--help" | "-h") => println!("{USAGE}"),
        _ => return Err(USAGE.into()),
    }
    Ok(())
}
