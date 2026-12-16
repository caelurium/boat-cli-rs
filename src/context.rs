use std::{
    env, fs,
    io::{ErrorKind, Write},
    path::PathBuf,
};

use anyhow::{Context, Result, ensure};
use clap::{CommandFactory, FromArgMatches};
use serde_json::json;

use crate::Cli;

pub fn config_dir() -> Result<PathBuf> {
    let root = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")))
        .context("set HOME or XDG_CONFIG_HOME to store sandbox context")?;
    Ok(root.join("boatr"))
}

fn path() -> Result<PathBuf> {
    Ok(config_dir()?.join("current"))
}

fn local() -> Result<String> {
    env::var("BOAT_SANDBOX_ID").context("self requires BOAT_SANDBOX_ID inside a sandbox")
}

pub fn resolve(value: &str) -> Result<String> {
    let id = match value {
        "self" => local()?,
        "current" => match env::var("BOATR_CURRENT") {
            Ok(id) => id,
            Err(_) => match fs::read_to_string(path()?) {
                Ok(id) => id,
                Err(e) if e.kind() == ErrorKind::NotFound => {
                    local().context("no current sandbox; run boatr use ID")?
                }
                Err(e) => return Err(e.into()),
            },
        },
        id => id.into(),
    };
    ensure!(
        !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')),
        "invalid sandbox ID"
    );
    Ok(id)
}

pub fn select(id: Option<String>, clear: bool, json: bool) -> Result<()> {
    let path = path()?;
    if clear {
        if let Err(e) = fs::remove_file(path)
            && e.kind() != ErrorKind::NotFound
        {
            return Err(e.into());
        }
        if json {
            println!("{}", json!({"id":null}));
        }
        return Ok(());
    }
    let selected = resolve(id.as_deref().unwrap_or("current"))?;
    if id.is_some() {
        let dir = path.parent().context("missing context directory")?;
        fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        tmp.write_all(selected.as_bytes())?;
        tmp.persist(path)?;
    }
    if json {
        println!("{}", json!({"id":selected}));
    } else {
        println!("{selected}");
    }
    Ok(())
}

// Only sandbox positionals resolve aliases. An argument named "current" in
// command text, environment names or file paths must stay literal.
fn configured() -> clap::Command {
    let mut command = Cli::command();
    for sub in command.get_subcommands_mut() {
        match sub.get_name() {
            "files" | "snapshot" => {
                for action in sub.get_subcommands_mut() {
                    configure(action, false);
                }
                configure(sub, false);
            }
            "info" | "ps" | "history" | "desktop" | "browser" | "ssh" | "extend" | "usage"
            | "resume" | "stop" | "fork" | "recover" | "conversations" | "events" => {
                configure(sub, true)
            }
            "share" | "unshare" | "rename" | "delete" | "forward" | "push" | "host" | "exec"
            | "snapshots" | "prompt" | "steer" | "interrupt" | "prompt-status" => {
                configure(sub, false)
            }
            _ => {}
        }
    }
    command
}

#[test]
fn validate_all_subcommands() {
    configured().debug_assert();
}

pub fn parse() -> Cli {
    let mut matches = configured().get_matches();
    Cli::from_arg_matches_mut(&mut matches).unwrap_or_else(|err| err.exit())
}

fn configure(cmd: &mut clap::Command, implicit: bool) {
    *cmd = std::mem::take(cmd).mut_args(|arg| {
        if arg.get_id() != "id" {
            return arg;
        }
        let arg = arg.value_parser(|s: &str| resolve(s).map_err(|err| err.to_string()));
        if implicit {
            arg.required(false).default_value("current")
        } else {
            arg
        }
    });
}
