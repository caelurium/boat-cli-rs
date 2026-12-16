use crate::auth::{Api, send};
use anyhow::{Context, Result, ensure};
use clap::Subcommand;
use reqwest::{Method, Url};
use serde_json::{Value, json};

const EVENTS: [&str; 6] = [
    "ready",
    "error",
    "archived",
    "hydrated",
    "degraded",
    "recovered",
];

#[derive(Subcommand)]
pub enum Webhook {
    /// Register an HTTPS endpoint and print its one-time signing secret.
    Create {
        url: String,
        #[arg(long)]
        name: Option<String>,
        /// Repeat or comma-separate. Defaults to all lifecycle events.
        #[arg(short,long,value_delimiter=',',value_parser=EVENTS)]
        event: Vec<String>,
    },
    List,
    /// Replace the signing secret immediately.
    Rotate {
        id: String,
    },
    Remove {
        id: String,
    },
}

#[derive(Subcommand)]
pub enum Telemetry {
    /// Replace the export configuration and send a test export.
    Set {
        endpoint: String,
        #[arg(short = 'H', long, value_name = "KEY=VALUE")]
        header: Vec<String>,
    },
    Unset,
}

fn https(endpoint: &str, otlp: bool) -> Result<()> {
    let url = Url::parse(endpoint)?;
    ensure!(
        url.scheme() == "https"
            && url.username().is_empty()
            && url.password().is_none()
            && (url.port().is_none() || (otlp && url.port() == Some(4318))),
        "expected HTTPS on port 443 or OTLP on 4318"
    );
    Ok(())
}

fn hook(v: &Value) -> Value {
    json!({"id":v["id"],"name":v["name"],"url":v["url"],"events":v["events"],
        "createdAt":v["createdAt"],"updatedAt":v["updatedAt"]})
}

impl Webhook {
    pub async fn run(self, api: &Api<'_>, json: bool) -> Result<()> {
        let result = match self {
            Self::List => {
                let data = send(api.request(Method::GET, &["webhooks"])?, None).await?;
                let rows = data["webhooks"]
                    .as_array()
                    .context("missing webhook list")?;
                if json {
                    println!("{}", Value::Array(rows.iter().map(hook).collect()));
                } else {
                    for row in rows {
                        println!(
                            "{}\t{}\t{}\t{}",
                            row["id"].as_str().unwrap_or("-"),
                            row["name"].as_str().unwrap_or("-"),
                            row["url"].as_str().unwrap_or("-"),
                            row["events"]
                        );
                    }
                }
                return Ok(());
            }
            Self::Create {
                url,
                name,
                mut event,
            } => {
                https(&url, false)?;
                if event.is_empty() {
                    event = EVENTS.map(String::from).to_vec();
                }
                let events: Vec<_> = event.iter().map(|e| format!("sandbox.{e}")).collect();
                send(
                    api.request(Method::POST, &["webhooks"])?,
                    Some(json!({"url":url,"name":name,"events":events})),
                )
                .await?
            }
            Self::Rotate { id } => {
                send(
                    api.request(Method::POST, &["webhooks", &id, "rotate"])?,
                    None,
                )
                .await?
            }
            Self::Remove { id } => {
                send(api.request(Method::DELETE, &["webhooks", &id])?, None).await?;
                if json {
                    println!("{}", json!({"removed":id}));
                } else {
                    println!("Removed {id}");
                }
                return Ok(());
            }
        };
        let secret = result["secret"]
            .as_str()
            .context("missing webhook secret")?;
        if json {
            println!(
                "{}",
                json!({"webhook":hook(&result["webhook"]),"secret":secret})
            );
        } else {
            if let Some(id) = result["webhook"]["id"].as_str() {
                eprintln!("Webhook ID: {id}");
            }
            println!("{secret}");
        }
        Ok(())
    }
}

pub async fn telemetry(action: Option<Telemetry>, api: &Api<'_>, json: bool) -> Result<()> {
    let (method, body) = match action {
        None => (Method::GET, None),
        Some(Telemetry::Unset) => (Method::DELETE, None),
        Some(Telemetry::Set { endpoint, header }) => {
            https(&endpoint, true)?;
            let mut headers = json!({});
            for pair in header {
                let (key, value) = pair.split_once('=').context("expected KEY=VALUE")?;
                ensure!(
                    !key.is_empty() && !value.is_empty(),
                    "empty telemetry header"
                );
                headers[key] = json!(value);
            }
            (
                Method::PUT,
                Some(json!({"endpoint":endpoint,"headers":headers})),
            )
        }
    };
    let result = send(api.request(method, &["telemetry"])?, body).await?;
    let t = &result["telemetry"];
    let mut names: Vec<&str> = Vec::new();
    if let Some(keys) = t["headers"].as_array() {
        names.extend(keys.iter().filter_map(Value::as_str));
    }
    let config=(!t.is_null()).then(||json!({"endpoint":t["endpoint"],"headers":names,"lastExportAt":t["lastExportAt"],"createdAt":t["createdAt"]}));
    let output = json!({"telemetry":config,"testOk":result["test"]["ok"],"testStatus":result["test"]["status"]});
    if json {
        println!("{output}");
    } else {
        println!("{output:#}");
    }
    ensure!(
        result["test"]["ok"] != false,
        "configuration saved but the test export failed"
    );
    Ok(())
}
