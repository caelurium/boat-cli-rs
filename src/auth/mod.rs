mod browser;
mod store;

use std::{env, time::Duration};

use anyhow::{Context, Result, ensure};
use boat_sdk::{Config, oauth::BoatOAuth};
use serde_json::json;
use tokio::time::timeout;

use crate::{Command, files::Files};
use store::{Session, Store};

// Public native client registered with Boat. The SDK supplies S256 PKCE.
const CLIENT_ID: &str = "boatapp_vV0v9ASFppni7ISfELj3de9X";
const REDIRECT: &str = "http://localhost:47863/callback";
const SCOPES: &[&str] = &[
    "account.read",
    "sandbox.update",
    "sandbox.read",
    "sandbox.create",
    "sandbox.stop",
    "sandbox.resume",
    "sandbox.fork",
    "sandbox.delete",
    "ssh",
    "host",
    "desktop",
    "exec",
    "agent.prompt",
    "file.read",
    "file.write",
    "snapshot.read",
    "snapshot.write",
    "environment.read",
    "environment.write",
];

async fn oauth() -> Result<BoatOAuth> {
    Ok(timeout(
        Duration::from_secs(30),
        BoatOAuth::public(CLIENT_ID, REDIRECT),
    )
    .await
    .context("Boat OAuth discovery timed out")??)
}

fn api_key() -> Result<Option<String>> {
    env::var_os("BOAT_API_KEY")
        .filter(|key| !key.is_empty())
        .map(|key| {
            key.into_string()
                .map_err(|_| anyhow::anyhow!("invalid BOAT_API_KEY"))
        })
        .transpose()
}

pub async fn login(no_browser: bool, json: bool) -> Result<()> {
    let pending = oauth().await?.begin(SCOPES)?;
    let callback = browser::authorize(pending.authorization_url(), no_browser).await?;
    let tokens = timeout(Duration::from_secs(30), pending.exchange(&callback))
        .await
        .context("Boat sign-in timed out; run boatr login again")??;
    let session = Session::new(tokens)?;
    Store::lock()?.save(&session)?;
    let overridden = api_key()?.is_some();
    if json {
        println!(
            "{}",
            json!({"signedIn":true,"scopes":session.scopes,"apiKeyOverride":overridden})
        );
    } else {
        println!("Signed in to Boat.");
        if overridden {
            eprintln!("Unset BOAT_API_KEY to use the saved login.");
        }
    }
    Ok(())
}

pub async fn logout(json: bool) -> Result<()> {
    let store = Store::lock()?;
    if let Some(session) = store.load()? {
        timeout(
            Duration::from_secs(30),
            oauth().await?.revoke(&session.refresh_token),
        )
        .await
        .context("Boat revocation timed out")??;
        store.remove()?;
    }
    let overridden = api_key()?.is_some();
    if json {
        println!("{}", json!({"signedIn":false,"apiKeyOverride":overridden}));
    } else {
        println!("Signed out of Boat OAuth.");
        if overridden {
            eprintln!("BOAT_API_KEY is still set.");
        }
    }
    Ok(())
}

pub fn status(json: bool) -> Result<()> {
    let (method, scopes) = if api_key()?.is_some() {
        ("api_key", None)
    } else if let Some(session) = Store::lock()?.load()? {
        ("oauth", Some(session.scopes))
    } else {
        ("none", None)
    };
    if json {
        println!("{}", json!({"method":method,"scopes":scopes}));
    } else {
        println!("Authentication: {method}");
        if let Some(scopes) = scopes {
            println!("Granted scopes: {}", scopes.join(", "));
        }
    }
    Ok(())
}

pub async fn config(command: &Command, url: Option<&str>) -> Result<Config> {
    if let Some(key) = api_key()? {
        let config = Config::new(&key)?;
        return Ok(match url {
            Some(base) => config.with_base_url(base)?,
            None => config,
        });
    }
    ensure!(
        url.is_none_or(|base| base.trim_end_matches('/') == "https://boat.dev/api/v1"),
        "custom API URLs require BOAT_API_KEY; unset BOAT_API_URL to use Boat OAuth"
    );

    let session = Store::lock()?
        .current(async |refresh_token| {
            timeout(
                Duration::from_secs(30),
                oauth().await?.refresh(refresh_token),
            )
            .await
            .context("Boat token refresh timed out")?
            .context("cannot refresh Boat session; run boatr login again")
        })
        .await?;
    let scope = match command {
        Command::Env(env) => {
            if env.needs_lookup() {
                ensure!(
                    session.scopes.iter().any(|s| s == "environment.read"),
                    "Boat login lacks environment.read; run boatr login to resolve environment names"
                );
            }
            env.scope()
        }
        Command::List(_) | Command::Info { .. } | Command::Usage { .. } => "sandbox.read",
        Command::Rename { .. } | Command::Extend { .. } => "sandbox.update",
        Command::Limits { .. } => "account.read",
        Command::New { .. } => "sandbox.create",
        Command::Stop { .. } => "sandbox.stop",
        Command::Resume { .. } => "sandbox.resume",
        Command::Fork { .. } => "sandbox.fork",
        Command::Delete { .. } => "sandbox.delete",
        Command::Exec(_) | Command::Ps { .. } | Command::History(_) => "exec",
        Command::Prompt(_) | Command::Steer { .. } | Command::Interrupt(_) => "agent.prompt",
        Command::Events(_) | Command::Conversations { .. } | Command::PromptStatus { .. } => {
            "sandbox.read"
        }
        Command::Host(_) => "host",
        Command::Desktop(_) | Command::Browser(_) => "desktop",
        Command::Ssh { .. }
        | Command::Scp { .. }
        | Command::Forward { .. }
        | Command::Push { .. } => "ssh",
        Command::Files(Files::Ls { .. } | Files::Get { .. }) => "file.read",
        Command::Files(_) => "file.write",
        Command::Snapshots(_) => "snapshot.read",
        Command::Snapshot(snapshot) => snapshot.scope(),
        Command::Login { .. } | Command::Logout | Command::Status | Command::Completions { .. } => {
            unreachable!()
        }
    };
    ensure!(
        session
            .scopes
            .iter()
            .any(|s| s == scope || (scope == "sandbox.delete" && s == "sandbox.delete-own")),
        "Boat login lacks {scope}; run boatr login and grant that permission"
    );
    if matches!(command, Command::Prompt(prompt) if !prompt.detach) {
        ensure!(
            session.scopes.iter().any(|s| s == "sandbox.read"),
            "Boat login lacks sandbox.read; run boatr login to follow replies or use --detach"
        );
    }
    Ok(Config::from_access_token(
        session.access_token.expose_secret(),
    )?)
}
