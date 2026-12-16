mod store;

use crate::{
    Cli, Command,
    auth::{Api, send},
};
use anyhow::{Context, Result, ensure};
use boat_sdk::{
    Client, SecretString,
    customer_keys::{CustomerAiCredentials, CustomerIdentity, RecoveryTarget},
};
use clap::Subcommand;
use reqwest::Method;
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    time::Duration,
};
use store::{Rotation, Store};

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
    /// Deliver sealed restore keys to a sandbox.
    Send {
        #[arg(value_parser=crate::context::resolve)]
        sandbox: String,
    },
    /// Generate and persist an age identity before registration.
    Create {
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Activate an existing age identity.
    Use { path: PathBuf },
    /// Verify and trust a local identity after rotation.
    Pin,
    /// Rotate the identity, or resume an interrupted rotation.
    Rotate {
        #[arg(long, conflicts_with = "new_key_file")]
        out: Option<PathBuf>,
        #[arg(long)]
        new_key_file: Option<PathBuf>,
    },
    /// Release data keys back to Boat.
    Off {
        #[arg(long, required = true)]
        yes: bool,
    },
    /// Permanently delete locked data. Requires BOAT_SESSION_TOKEN.
    Forget {
        #[arg(long)]
        confirm: String,
        #[arg(long, required = true)]
        yes: bool,
    },
    /// Recover data from a retired identity.
    Recover {
        #[arg(long)]
        old_key_file: PathBuf,
        /// Explicitly release keys to Boat when customer encryption is off.
        #[arg(long)]
        boat_managed: bool,
    },
}

pub async fn prepare(cli: &Cli, client: Client, api: &Api<'_>) -> Result<Option<(Client, bool)>> {
    let file = cli.key_file.as_deref();
    let explicit = file.is_some() || env::var_os("BOAT_PRIVATE_KEY").is_some();
    let command = &cli.command;
    if let Command::Key(key) = command {
        let result = match key {
            Key::Status | Key::Public => {
                let data = send(api.cli_request(Method::GET, &["account", "key"])?, None).await?;
                if matches!(key, Key::Public) {
                    let key = &data["key"];
                    ensure!(key.is_object(), "no customer key registered");
                    json!({"publicKey":key["publicKey"],"recipient":key["recipient"],"fingerprint":key["fingerprint"]})
                } else {
                    data
                }
            }
            Key::Passkeys => {
                send(
                    api.cli_request(Method::GET, &["account", "key", "passkeys"])?,
                    None,
                )
                .await?
            }
            Key::RemovePasskey { id } => {
                send(
                    api.cli_request(Method::DELETE, &["account", "key", "passkeys", id])?,
                    None,
                )
                .await?;
                json!({"removed":id})
            }
            _ => {
                let mut store =
                    Store::open(&client, cli.api_url.as_deref(), cli.org.as_deref(), true)
                        .await?
                        .context("missing key store")?;
                key.run(&client, &mut store, file).await?
            }
        };
        if cli.json {
            println!("{result}");
        } else {
            println!("{result:#}");
        }
        return Ok(None);
    }
    let required = explicit
        || matches!(
            command,
            Command::Ai(crate::ai::Action::Push { .. })
                | Command::Env(crate::environments::Env::Push { .. })
        );
    if let Some(store) = Store::open(
        &client,
        cli.api_url.as_deref(),
        cli.org.as_deref(),
        required,
    )
    .await?
        && (required || store.active())
    {
        let (client, identity) = store.pinned(&client, file).await?;
        drop(store);
        match command {
            Command::Ai(crate::ai::Action::Push {
                sandboxes,
                codex_auth,
            }) => {
                push(
                    &client,
                    &identity,
                    sandboxes.clone(),
                    None,
                    codex_auth.clone(),
                    cli.json,
                )
                .await?;
            }
            Command::Env(crate::environments::Env::Push { name, sandboxes }) => {
                push(
                    &client,
                    &identity,
                    sandboxes.clone(),
                    Some(name),
                    None,
                    cli.json,
                )
                .await?;
            }
            _ => return Ok(Some((client, true))),
        }
        return Ok(None);
    }
    Ok(Some((client, false)))
}

impl Key {
    async fn run(&self, client: &Client, store: &mut Store, file: Option<&Path>) -> Result<Value> {
        if store.rotation().is_some() {
            ensure!(
                matches!(self, Self::Rotate { .. } | Self::Forget { .. }),
                "rotation pending; rerun boatr key rotate"
            );
        }
        Ok(match self {
            Self::Create { .. } | Self::Use { .. } => {
                let (path, id) = match self {
                    Self::Create { out } => {
                        ensure!(!store.active(), "a key is already pinned; use key rotate");
                        let path = std::path::absolute(
                            out.clone()
                                .unwrap_or_else(|| store.dir.join("customer-key.txt")),
                        )?;
                        let id = store::generate(&path)?;
                        eprintln!("Saved identity: {}", path.display());
                        (path, id)
                    }
                    Self::Use { path } => (std::path::absolute(path)?, store::read(path)?),
                    _ => unreachable!(),
                };
                store.check(&id)?;
                store.begin_activation(&path, &id)?;
                let activation = client.use_customer_key(&id).await.with_context(|| {
                    format!(
                        "activation incomplete; retry with boatr key use {}",
                        path.display()
                    )
                })?;
                let scripts = store.scripts(&activation.scripts)?;
                if let Some(saved) = &scripts {
                    eprintln!("Setup scripts saved for manual use: {}", saved.display());
                }
                let pin = client.pin_customer_key(&id).await?;
                store.activate(pin, Some(path.clone()))?;
                ensure!(
                    activation.pending_environments.is_empty(),
                    "key active; pending environments: {}. Retry boatr key use {}",
                    activation.pending_environments.join(", "),
                    path.display()
                );
                json!({"enabled":true,"recipient":id.recipient(),"file":path,"scripts":scripts})
            }
            Self::Pin => {
                let identity = store.identity(file)?;
                let pin = client.pin_customer_key(&identity).await?;
                let output = json!({"pin":pin});
                store.activate(pin, store.path(file)?)?;
                output
            }
            Self::Send { sandbox } => {
                let (_, id) = store.pinned(client, file).await?;
                let count = client
                    .send_customer_keys(sandbox, &id, Duration::from_secs(600))
                    .await?;
                json!({"sandbox":sandbox,"delivered":count})
            }
            Self::Rotate { out, new_key_file } => {
                if store.rotation().is_none() {
                    let old = store
                        .path(file)?
                        .context("rotation requires a durable old --key-file")?;
                    let (_, identity) = store.pinned(client, Some(&old)).await?;
                    let new = std::path::absolute(
                        new_key_file
                            .as_ref()
                            .or(out.as_ref())
                            .cloned()
                            .unwrap_or_else(|| old.with_extension("next.txt")),
                    )?;
                    let replacement = if new_key_file.is_some() {
                        store::read(&new)?
                    } else {
                        store::generate(&new)?
                    };
                    ensure!(
                        identity.recipient() != replacement.recipient(),
                        "replacement must differ from current identity"
                    );
                    store.start(Rotation {
                        old,
                        new,
                        old_recipient: identity.recipient(),
                        new_recipient: replacement.recipient(),
                    })?;
                }
                let record = store.rotation().context("missing rotation journal")?;
                if let Some(path) = file {
                    ensure!(
                        std::path::absolute(path)? == record.old,
                        "use the original key file to resume"
                    );
                }
                if let Some(path) = new_key_file.as_ref().or(out.as_ref()) {
                    ensure!(
                        std::path::absolute(path)? == record.new,
                        "use the recorded replacement to resume"
                    );
                }
                let old = store::read(&record.old)?;
                let new = store::read(&record.new)?;
                ensure!(
                    old.recipient() == record.old_recipient
                        && new.recipient() == record.new_recipient,
                    "rotation identity changed"
                );
                let path = record.new.clone();
                let moved = client
                    .rotate_customer_key(&old, &new)
                    .await
                    .context("rotation incomplete; rerun boatr key rotate with the same files")?;
                store.activate(client.pin_customer_key(&new).await?, Some(path.clone()))?;
                json!({"file":path,"recipient":new.recipient(),"moved":moved})
            }
            Self::Off { .. } => {
                let (_, id) = store.pinned(client, file).await?;
                let moved = client.disable_customer_key(&id).await?;
                store.clear()?;
                json!({"enabled":false,"moved":moved})
            }
            Self::Forget { confirm, .. } => {
                client.forget_customer_key(confirm).await?;
                store.clear()?;
                json!({"enabled":false,"forgotten":true})
            }
            Self::Recover {
                old_key_file,
                boat_managed,
            } => {
                let old = store::read(old_key_file)?;
                let current;
                let target = if *boat_managed {
                    RecoveryTarget::BoatManaged
                } else {
                    current = store.pinned(client, file).await?.1;
                    RecoveryTarget::Current(&current)
                };
                json!({"moved":client.recover_customer_key(&old,target).await?})
            }
            _ => unreachable!(),
        })
    }
}

async fn push(
    client: &Client,
    id: &CustomerIdentity,
    mut targets: Vec<String>,
    environment: Option<&str>,
    codex: Option<PathBuf>,
    json: bool,
) -> Result<()> {
    let mut credentials = CustomerAiCredentials::default();
    let contents = if let Some(name) = environment {
        let contents = client.load_customer_environment(name, id).await?;
        if targets.is_empty() {
            targets = client.customer_environment_targets(name).await?;
        }
        Some(contents)
    } else {
        for key in [
            "ANTHROPIC_API_KEY",
            "CLAUDE_CODE_OAUTH_TOKEN",
            "OPENAI_API_KEY",
            "OPENROUTER_API_KEY",
            "LLMGATEWAY_API_KEY",
            "DEEPSEEK_API_KEY",
            "MOONSHOT_API_KEY",
            "MISTRAL_API_KEY",
            "XAI_API_KEY",
            "OPENCODE_API_KEY",
            "GEMINI_API_KEY",
        ] {
            if let Ok(value) = env::var(key)
                && !value.is_empty()
            {
                credentials.env.insert(key.into(), SecretString::new(value));
            }
        }
        if let Some(path) = codex {
            credentials.codex_auth_json = Some(SecretString::new(fs::read_to_string(path)?));
        }
        ensure!(
            !credentials.env.is_empty() || credentials.codex_auth_json.is_some(),
            "no provider credentials selected"
        );
        None
    };
    let mut failed = 0;
    for sandbox in targets {
        let result = if let Some(contents) = &contents {
            client
                .push_customer_environment(&sandbox, id, contents)
                .await
        } else {
            client.push_customer_ai(&sandbox, id, &credentials).await
        };
        if json {
            println!("{}", json!({"sandbox":sandbox,"delivered":result.is_ok()}));
        } else if result.is_ok() {
            println!("{sandbox}  delivered");
        }
        if let Err(err) = result {
            failed += 1;
            eprintln!("{sandbox}: {err}");
        }
    }
    ensure!(failed == 0, "delivery failed for {failed} sandbox(es)");
    Ok(())
}

pub fn provisioned<T>(result: Result<T, boat_sdk::Error>) -> Result<T> {
    match result {
        Err(boat_sdk::Error::DeliveryPending { sandbox_ids }) => anyhow::bail!(
            "provisioning accepted; do not repeat it. Run boatr key send ID for: {}",
            sandbox_ids.join(", ")
        ),
        other => Ok(other?),
    }
}
