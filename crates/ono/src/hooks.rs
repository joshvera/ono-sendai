//! `ono hooks install|status|remove`.
use crate::{
    Outcome,
    args::Args,
    config::{self, State},
};
use ono_harnesses::{
    event::Harness,
    install::{Installer, has_hooks},
    report,
};
use onod::config::{self as names, Config, HarnessConfig};
use std::{fs, path::Path, process::ExitCode};

const USAGE: &str = "\
usage: ono hooks install --harness NAME (--config-dir DIR | --default)
       ono hooks remove --harness NAME
       ono hooks status

NAME is claude, codex, agy or pi. DIR is what the agent will run with: its
CLAUDE_CONFIG_DIR or CODEX_HOME, or a whole HOME for agy and pi. Pass --default
only after stopping Axo so ono can install hooks in the default directory.

For agy, install also adds the tool with which a worker reports how a turn went,
and the one permission to use it. Every agy with that HOME gets both.";

pub fn run(mut args: Args) -> Outcome {
    if args.help(USAGE) {
        return Ok(ExitCode::SUCCESS);
    }
    let action = args.next_word();
    let state = State::from(&mut args)?;
    let (mut config, revision) = state.edit()?;
    let record = |config: &Config| {
        revision.save(config).map_err(|e| {
            format!("{e}. The hooks changed. To update config.json, run the same command again.")
        })
    };
    match action.as_deref() {
        Some("install") => {
            let harness = required(&mut args)?;
            let use_default = args.flag("--default");
            let given = args.path("--config-dir")?;
            if use_default && given.is_some() {
                return Err("pass either --config-dir or --default, not both".into());
            }
            let config_dir = if use_default {
                Installer::default_config_dir(harness, &config::home()?)
            } else {
                given.ok_or("--config-dir is missing")?
            };
            args.done()?;
            let hooks = installer()?
                .allow_default(use_default)
                .install(harness, &config_dir)
                .map_err(|e| e.to_string())?;
            println!("installed ono's hooks in {}", hooks.display());
            let entry = HarnessConfig { config_dir, hooks };
            config
                .harnesses
                .insert(names::name(harness).to_owned(), entry);
            record(&config)?;
        }
        Some("remove") => {
            let harness = required(&mut args)?;
            args.done()?;
            let name = names::name(harness);
            let entry = config
                .harnesses
                .get(name)
                .ok_or_else(|| format!("ono's hooks are not installed for {name}"))?;
            let allow_default =
                entry.config_dir == Installer::default_config_dir(harness, &config::home()?);
            let hooks = installer()?
                .allow_default(allow_default)
                .uninstall(harness, &entry.config_dir)
                .map_err(|e| e.to_string())?;
            println!("removed ono's hooks from {}", hooks.display());
            config.harnesses.remove(name);
            record(&config)?;
        }
        Some("status") => {
            args.done()?;
            let mut good = true;
            for (line, ok) in check(&config) {
                println!("{line}");
                good &= ok;
            }
            return Ok(if good {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            });
        }
        _ => return Err(USAGE.into()),
    }
    Ok(ExitCode::SUCCESS)
}

fn required(args: &mut Args) -> Result<Harness, String> {
    names::harness(&args.option("--harness")?.ok_or("--harness is missing")?)
}

/// The hooks run this very program, wherever it is now.
fn installer() -> Result<Installer, String> {
    let ono = std::env::current_exe().map_err(|e| e.to_string())?;
    Installer::new(&ono, &config::home()?).map_err(|e| e.to_string())
}

/// Lines for each configured harness, and whether its hooks are in place. `agy` also needs
/// two entries of its own to report how a turn went. Claude Code gets that from onod.
pub fn check(config: &Config) -> Vec<(String, bool)> {
    if config.harnesses.is_empty() {
        return vec![("no hooks are installed".into(), false)];
    }
    config
        .harnesses
        .iter()
        .flat_map(|(name, entry)| {
            let file = entry.hooks.display();
            let hooks = match find(&entry.hooks, name) {
                Ok(()) => (format!("{name}: hooks are in {file}"), true),
                Err(problem) => (format!("{name}: {problem} in {file}"), false),
            };
            std::iter::once(hooks).chain(can_report(name, entry))
        })
        .collect()
}

fn can_report(name: &str, entry: &HarnessConfig) -> Option<(String, bool)> {
    if names::harness(name) != Ok(Harness::Agy) {
        return None;
    }
    let ready = std::env::current_exe()
        .map_err(|e| e.to_string())
        .and_then(|ono| {
            report::is_ready(Harness::Agy, &entry.config_dir, &ono).map_err(|e| e.to_string())
        });
    Some(match ready {
        Ok(()) => (format!("{name}: can report how a turn went"), true),
        Err(why) => (
            format!("{name}: cannot report how a turn went, since {why}: see `ono hooks install`"),
            false,
        ),
    })
}

fn find(file: &Path, name: &str) -> Result<(), String> {
    let text = fs::read_to_string(file).map_err(|e| format!("cannot read the hooks ({e})"))?;
    let ono = std::env::current_exe().map_err(|e| e.to_string())?;
    if !has_hooks(&text, name) {
        return Err("ono's hooks are missing".into());
    }
    if !text.contains(&*ono.to_string_lossy()) {
        return Err("the hooks run another copy of ono".into());
    }
    Ok(())
}
