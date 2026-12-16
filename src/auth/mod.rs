mod browser;
mod store;

use std::{env, time::Duration};

use anyhow::{Context, Result, ensure};
use boat_sdk::{Config, SecretString, oauth::BoatOAuth};
use serde_json::json;
use tokio::time::timeout;

use crate::{Command, files::Files};
use store::{Session, Store};

// Public native client registered with Boat. The SDK supplies S256 PKCE.
const CLIENT_ID: &str = "boatapp_vV0v9ASFppni7ISfELj3de9X";
const REDIRECT: &str = "http://localhost:47863/callback";
const SCOPES: &[&str] = &[
    "account.read",
    "billing.write",
    "sandbox.update",
    "sandbox.read",
    "sandbox.create",
    "sandbox.stop",
    "sandbox.resume",
    "sandbox.fork",
    "sandbox.delete",
    "ssh",
    "host",
    "network.write",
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

pub fn status(json: bool) -> Result<bool> {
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
    Ok(method != "none")
}

// SDK 0.7 exposes generic GET/POST only. Use the same validated credentials
// for the remaining verbs, and never follow a redirect with them.
pub struct Api<'a> {
    base: &'a str,
    org: Option<&'a str>,
    token: SecretString,
}

impl Api<'_> {
    /// CLI-only routes live on the same Boat origin as the public API.
    pub fn cli_request(
        &self,
        method: reqwest::Method,
        path: &[&str],
    ) -> Result<reqwest::RequestBuilder> {
        let base = if self.base.trim_end_matches('/') == "https://boat.dev/api/v1" {
            "https://boat.dev/api/boat"
        } else {
            self.base
        };
        self.at(base, method, path)
    }

    pub fn request(
        &self,
        method: reqwest::Method,
        path: &[&str],
    ) -> Result<reqwest::RequestBuilder> {
        self.at(self.base, method, path)
    }

    fn at(
        &self,
        base: &str,
        method: reqwest::Method,
        path: &[&str],
    ) -> Result<reqwest::RequestBuilder> {
        let mut url = reqwest::Url::parse(base)?;
        ensure!(
            path.iter().all(|s| !matches!(*s, "" | "." | "..")),
            "invalid API path"
        );
        url.path_segments_mut()
            .map_err(|_| anyhow::anyhow!("invalid API root"))?
            .pop_if_empty()
            .extend(path);
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(60))
            .build()?;
        let mut request = http
            .request(method, url)
            .bearer_auth(self.token.expose_secret());
        if let Some(org) = self.org {
            request = request.header("X-Boat-Org", org);
        }
        Ok(request)
    }
}

pub async fn send(
    mut request: reqwest::RequestBuilder,
    body: Option<serde_json::Value>,
) -> Result<serde_json::Value> {
    if let Some(data) = body {
        request = request
            .header("Content-Type", "application/json")
            .body(data.to_string());
    }
    let response = request.send().await?.error_for_status()?;
    ensure!(response.status().is_success(), "Boat refused the request");
    if response.status() == reqwest::StatusCode::NO_CONTENT {
        return Ok(json!({"ok":true}));
    }
    let data: serde_json::Value = serde_json::from_slice(&response.bytes().await?)?;
    ensure!(
        data["ok"] != false && data["success"] != false,
        "Boat reported an unsuccessful operation"
    );
    Ok(data)
}

// Boat requires a first-party browser session for this irreversible change.
pub async fn enable_retention(url: Option<&str>, org: Option<&str>, json: bool) -> Result<()> {
    let base = "https://boat.dev/api/v1";
    ensure!(
        url.is_none_or(|u| u.trim_end_matches('/') == base),
        "retention changes require the hosted Boat API"
    );
    let token=env::var("BOAT_SESSION_TOKEN").context("delete-on-stop requires a browser session in BOAT_SESSION_TOKEN; API keys and OAuth cannot enable it")?;
    ensure!(!token.trim().is_empty(), "empty browser session");
    let api = Api {
        base,
        org,
        token: SecretString::new(token),
    };
    let path = ["account", "data-retention"];
    let current = send(api.request(reqwest::Method::GET, &path)?, None).await?;
    let result = if current["enabled"]
        .as_bool()
        .context("missing retention status")?
    {
        current
    } else {
        send(
            api.request(reqwest::Method::PATCH, &path)?,
            Some(json!({"enabled":true,"confirmation":"delete archived sandbox data"})),
        )
        .await?
    };
    ensure!(
        result["enabled"] == true,
        "server did not confirm delete-on-stop"
    );
    crate::compliance::show(result, json);
    Ok(())
}

pub async fn config<'a>(
    command: &Command,
    url: Option<&'a str>,
    org: Option<&'a str>,
) -> Result<(Config, Api<'a>)> {
    let base = url.unwrap_or("https://boat.dev/api/v1");
    if matches!(command, Command::Key(crate::keys::Key::Forget { .. })) {
        ensure!(
            base.trim_end_matches('/') == "https://boat.dev/api/v1",
            "key forget requires the hosted Boat API"
        );
        let token=SecretString::new(env::var("BOAT_SESSION_TOKEN").context("key forget requires a first-party BOAT_SESSION_TOKEN; use the Boat dashboard if unavailable")?);
        return Ok((
            Config::from_session_token(token.expose_secret())?,
            Api { base, org, token },
        ));
    }
    if let Some(key) = api_key()? {
        return Ok((
            Config::new(&key)?.with_base_url(base)?,
            Api {
                base,
                org,
                token: SecretString::new(key),
            },
        ));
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
        Command::Org {
            action: Some(crate::org::Org::Migrate { .. }),
        } => "billing.write",
        Command::Org {
            action: Some(crate::org::Org::Transfer { .. } | crate::org::Org::Delete { .. }),
        } => "account.admin",
        Command::Limits { .. } | Command::Org { .. } => "account.read",
        Command::New(_) => "sandbox.create",
        Command::Recover { .. } | Command::Share { .. } | Command::Unshare { .. } => {
            "sandbox.update"
        }
        Command::Network(action) => action.scope(),
        Command::ApiKey(action) => action.scope(),
        Command::Ai(action) => action.scope(),
        Command::Dpa {
            action:
                Some(
                    crate::compliance::Dpa::Send(_)
                    | crate::compliance::Dpa::Resend { .. }
                    | crate::compliance::Dpa::Cancel { .. },
                ),
        }
        | Command::Subprocessors {
            action:
                Some(
                    crate::compliance::Processors::Notify(_)
                    | crate::compliance::Processors::Object { .. },
                ),
        } => "account.admin",
        Command::Dpa { .. }
        | Command::Subprocessors { .. }
        | Command::DataRetention(_)
        | Command::Deletion(_) => "account.read",
        Command::Key(_) => "account.read",
        Command::Ci(ci) => ci.scope(),
        Command::App(_) | Command::Webhook(_) | Command::Telemetry { .. } => "account.admin",
        Command::Billing {
            action:
                None
                | Some(
                    crate::billing::Plan::Status
                    | crate::billing::Plan::Subscription { tier: None, .. },
                ),
            ..
        }
        | Command::Wallet {
            action: None | Some(crate::billing::Wallet::Status),
        } => "account.read",
        Command::Billing { .. } | Command::Wallet { .. } => "billing.write",
        Command::Run(job) => {
            job.check_scopes(&session.scopes)?;
            "sandbox.create"
        }
        Command::Stop {
            status: Some(_), ..
        } => "sandbox.read",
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
        Command::Use { .. }
        | Command::Login { .. }
        | Command::Logout
        | Command::Status { .. }
        | Command::Completions { .. } => {
            unreachable!()
        }
    };
    ensure!(
        scope != "account.admin",
        "this operation requires BOAT_API_KEY with account.admin; OAuth cannot grant it"
    );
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
    Ok((
        Config::from_access_token(session.access_token.expose_secret())?,
        Api {
            base,
            org,
            token: session.access_token,
        },
    ))
}
