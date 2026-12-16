use crate::{
    Cli, Command,
    auth::{Api, send},
};
use anyhow::{Context, Result, ensure};
use clap::Subcommand;
use reqwest::Method;
use serde_json::json;
use std::{
    env,
    path::PathBuf,
    process::{Command as Process, ExitCode},
};

#[derive(Subcommand)]
pub enum Key {
    /// Inspect account key and rotation state.
    Status,
    /// Print the registered public key and fingerprint.
    Public,
    /// List dashboard passkeys.
    Passkeys,
    /// Revoke a dashboard passkey.
    RemovePasskey { id: String },
    /// Send sealed restore keys to a sandbox.
    Send {
        #[arg(value_parser=crate::context::resolve)]
        sandbox: String,
    },
    /// Generate a local age key and lock new data.
    Create {
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Enable an existing age identity.
    Use { path: PathBuf },
    /// Trust the current local key after rotation.
    Pin,
    /// Rotate or finish a rotation.
    Rotate {
        #[arg(long, conflicts_with = "new_key_file")]
        out: Option<PathBuf>,
        #[arg(long)]
        new_key_file: Option<PathBuf>,
    },
    /// Return data to Boat-managed encryption.
    Off {
        #[arg(long, required = true)]
        yes: bool,
    },
    /// Permanently erase locked data after losing a key.
    Forget {
        #[arg(long)]
        confirm: String,
        #[arg(long, required = true)]
        yes: bool,
    },
    /// Recover data locked by a previous key.
    Recover {
        #[arg(long)]
        old_key_file: PathBuf,
    },
}

impl Key {
    pub async fn run(self, api: &Api<'_>, json: bool) -> Result<()> {
        let result = match self {
            Self::Status | Self::Public => {
                let data = send(api.cli_request(Method::GET, &["account", "key"])?, None).await?;
                let key = &data["key"];
                if matches!(self, Self::Public) {
                    ensure!(key.is_object(), "no customer key registered");
                    json!({"publicKey":key["publicKey"],"recipient":key["recipient"],"fingerprint":key["fingerprint"]})
                } else {
                    data
                }
            }
            Self::Passkeys => {
                send(
                    api.cli_request(Method::GET, &["account", "key", "passkeys"])?,
                    None,
                )
                .await?
            }
            Self::RemovePasskey { id } => {
                send(
                    api.cli_request(Method::DELETE, &["account", "key", "passkeys", &id])?,
                    None,
                )
                .await?;
                json!({"removed":id})
            }
            _ => unreachable!(),
        };
        if json {
            println!("{result}");
        } else {
            println!("{result:#}");
        }
        Ok(())
    }
}

// The Rust SDK cannot seal restore grants. Keep private key material and
// helper authentication entirely outside boatr's HTTP and OAuth clients.
pub fn sealed(cli: &Cli) -> Result<Option<ExitCode>> {
    let mut args = Vec::<std::ffi::OsString>::new();
    let mut add = |s: &str| args.push(s.into());
    match &cli.command {
        Command::Key(Key::Status | Key::Public | Key::Passkeys | Key::RemovePasskey { .. }) => {}
        Command::Key(action) => {
            add("key");
            match action {
                Key::Send { sandbox } => {
                    add("send");
                    add(sandbox);
                }
                Key::Create { out } => {
                    add("create");
                    if let Some(path) = out {
                        add("--out");
                        args.push(path.into());
                    }
                }
                Key::Use { path } => {
                    add("use");
                    args.push(path.into());
                }
                Key::Pin => add("pin"),
                Key::Rotate { out, new_key_file } => {
                    add("rotate");
                    if let Some(path) = out {
                        add("--out");
                        args.push(path.into());
                    } else if let Some(path) = new_key_file {
                        add("--new-key-file");
                        args.push(path.into());
                    }
                }
                Key::Off { .. } => {
                    add("off");
                    add("--yes");
                }
                Key::Forget { confirm, .. } => {
                    add("forget");
                    add("--yes");
                    add("--confirm");
                    add(confirm);
                }
                Key::Recover { old_key_file } => {
                    add("recover");
                    add("--old-key-file");
                    args.push(old_key_file.into());
                }
                _ => unreachable!(),
            }
        }
        Command::Ai(crate::ai::Action::Push {
            sandboxes,
            codex_auth,
        }) => {
            add("ai");
            add("push");
            for id in sandboxes {
                add(id);
            }
            if let Some(file) = codex_auth {
                add("--codex-auth");
                args.push(file.into());
            }
        }
        Command::Env(crate::environments::Env::Push { name, sandboxes }) => {
            add("env");
            add("push");
            add(name);
            for id in sandboxes {
                add(id);
            }
        }
        _ => {}
    }
    if args.is_empty() {
        ensure!(
            cli.key_file.is_none(),
            "--key-file is only supported for sealed key operations, ai push and env push"
        );
        return Ok(None);
    }
    let helper = PathBuf::from(env::var_os("BOATR_KEY_HELPER").context(
        "set BOATR_KEY_HELPER to the absolute path of the official boat CLI for sealed operations",
    )?);
    ensure!(
        helper.is_absolute() && helper.canonicalize()? != env::current_exe()?.canonicalize()?,
        "expected an absolute path to boat, not boatr"
    );
    ensure!(
        args.iter()
            .all(|arg| !arg.to_string_lossy().starts_with('-')
                || matches!(
                    arg.to_str(),
                    Some(
                        "--out"
                            | "--new-key-file"
                            | "--old-key-file"
                            | "--codex-auth"
                            | "--confirm"
                            | "--yes"
                    )
                )),
        "unexpected option in sealed command"
    );
    let mut cmd = Process::new(helper);
    cmd.arg("--no-update");
    if let Some(path) = &cli.key_file {
        cmd.arg("--key-file").arg(path);
    }
    if let Some(org) = &cli.org {
        cmd.arg("--org").arg(org);
    }
    if let Some(url) = &cli.api_url {
        cmd.arg("--api-url").arg(url);
    }
    if cli.json {
        cmd.arg("--json");
    }
    let status = cmd.args(args).status().context("run Boat key helper")?;
    Ok(Some(ExitCode::from(status.code().unwrap_or(1) as u8)))
}
