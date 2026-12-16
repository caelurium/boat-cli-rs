use crate::auth::{Api, send};
use anyhow::{Context, Result, ensure};
use clap::Subcommand;
use reqwest::{Method, Url};
use serde_json::{Value, json};

#[derive(Subcommand)]
pub enum App {
    /// List owned apps and connected products.
    List,
    /// Disconnect a product by name or client ID.
    Disconnect { app: String },
    /// Register a client. Confidential clients receive a secret once.
    Create {
        name: String,
        #[arg(long,required=true,value_parser=redirect)]
        redirect_uri: Vec<String>,
        #[arg(long)]
        website: Option<String>,
        /// Register a public client for a CLI, desktop or mobile app.
        #[arg(long)]
        no_secret: bool,
    },
    /// Change an owned app. Redirect URIs replace the complete list.
    Update {
        app: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        website: Option<String>,
        #[arg(long,value_parser=redirect)]
        redirect_uri: Vec<String>,
    },
    /// Replace a confidential client's secret.
    Secret { app: String },
    /// Delete the app and revoke every user's access.
    Delete {
        app: String,
        #[arg(long, required = true)]
        yes: bool,
    },
}

fn redirect(input: &str) -> Result<String> {
    let url = Url::parse(input)?;
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    ensure!(
        (url.scheme() == "https" || (local && url.scheme() == "http"))
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none(),
        "expected an HTTPS or local HTTP redirect without credentials or fragment"
    );
    Ok(input.into())
}

fn resolve<'a>(inventory: &'a Value, group: &str, selector: &str) -> Result<&'a str> {
    let rows = inventory[group]
        .as_array()
        .context("missing application list")?;
    let mut ids = rows
        .iter()
        .filter(|r| r["clientId"] == selector || r["name"] == selector || r["appName"] == selector);
    let selected = ids
        .next()
        .context("no matching application; run boatr app list")?;
    ensure!(
        ids.next().is_none(),
        "ambiguous application; specify the client ID"
    );
    selected["clientId"].as_str().context("missing client ID")
}

fn metadata(row: &Value) -> Value {
    let mut result = json!({});
    for key in [
        "clientId",
        "clientType",
        "name",
        "appName",
        "homepageUrl",
        "redirectUris",
        "scopes",
        "createdAt",
        "connectedAt",
        "lastUsedAt",
    ] {
        if let Some(value) = row.get(key) {
            result[key] = value.clone();
        }
    }
    result
}

impl App {
    pub async fn run(self, api: &Api<'_>, json: bool) -> Result<()> {
        let path = ["oauth", "apps"];
        let list = async || send(api.cli_request(Method::GET, &path)?, None).await;
        let output = match self {
            Self::List => {
                let inventory = list().await?;
                let mut output = json!({});
                for group in ["apps", "connections"] {
                    output[group] = Value::Array(
                        inventory[group]
                            .as_array()
                            .context("missing OAuth inventory")?
                            .iter()
                            .map(metadata)
                            .collect(),
                    );
                }
                output
            }
            Self::Create {
                name,
                redirect_uri,
                website,
                no_secret,
            } => {
                let mut body = json!({"name":name,"clientType":if no_secret{"public"}else{"confidential"},"redirectUris":redirect_uri});
                if let Some(site) = website {
                    body["homepageUrl"] = json!(site);
                }
                send(api.cli_request(Method::POST, &path)?, Some(body)).await?
            }
            Self::Disconnect { app } => {
                let inventory = list().await?;
                let id = resolve(&inventory, "connections", &app)?;
                send(
                    api.cli_request(Method::DELETE, &["oauth", "connections", id])?,
                    None,
                )
                .await?;
                json!({"disconnected":id})
            }
            Self::Update {
                app,
                name,
                website,
                redirect_uri,
            } => {
                let mut body = json!({});
                if let Some(name) = name {
                    body["name"] = json!(name);
                }
                if let Some(site) = website {
                    body["homepageUrl"] = json!(site);
                }
                if !redirect_uri.is_empty() {
                    body["redirectUris"] = json!(redirect_uri);
                }
                ensure!(body != json!({}), "provide a name, website or redirect URI");
                let inventory = list().await?;
                let id = resolve(&inventory, "apps", &app)?;
                let data = send(
                    api.cli_request(Method::PATCH, &["oauth", "apps", id])?,
                    Some(body),
                )
                .await?;
                json!({"updated":id,"app":metadata(&data["app"])})
            }
            Self::Secret { app } => {
                let inventory = list().await?;
                let id = resolve(&inventory, "apps", &app)?;
                send(
                    api.cli_request(Method::POST, &["oauth", "apps", id, "secret"])?,
                    None,
                )
                .await?
            }
            Self::Delete { app, .. } => {
                let inventory = list().await?;
                let id = resolve(&inventory, "apps", &app)?;
                send(
                    api.cli_request(Method::DELETE, &["oauth", "apps", id])?,
                    None,
                )
                .await?;
                json!({"deleted":id})
            }
        };
        if json {
            println!("{output}");
        } else {
            println!("{output:#}");
        }
        Ok(())
    }
}
