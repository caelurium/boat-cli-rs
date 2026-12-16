use crate::auth::Api;
use anyhow::{Context, Result, ensure};
use boat_sdk::Client;
use clap::{Args, Subcommand};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::time::{sleep, timeout};

#[derive(Args)]
pub struct Policy {
    /// Outbound policy. Use allow with one or more --allow entries.
    #[arg(long,value_parser=["open","deny","allow","environment"])]
    network: Option<String>,
    #[arg(long)]
    allow: Vec<String>,
    #[arg(long,value_parser=["open","boat-only"])]
    inbound: Option<String>,
    #[arg(long)]
    allow_from: Vec<String>,
    #[arg(long, conflicts_with = "clear_https_allow")]
    https_allow_from: Vec<String>,
    #[arg(long)]
    clear_https_allow: bool,
}

impl Policy {
    fn body(self, add: Vec<String>, https_add: Vec<String>) -> Result<Value> {
        let mut body = json!({});
        ensure!(
            self.allow.len() <= 100
                && (self.network.as_deref() == Some("allow")) != self.allow.is_empty(),
            "allow mode requires 1–100 --allow entries; other modes take none"
        );
        if let Some(mode) = self.network {
            body["mode"] = json!(mode);
        }
        if let Some(inbound) = self.inbound {
            body["inbound"] = json!(inbound);
        }
        if !add.is_empty() || !self.allow_from.is_empty() {
            ensure!(
                body["inbound"] != "open",
                "direct allowlists require boat-only inbound"
            );
            body["inbound"] = json!("boat-only");
        }
        if self.clear_https_allow {
            body["httpsAllow"] = json!([]);
        }
        for (field, values) in [
            ("allow", self.allow),
            ("inboundAllow", self.allow_from),
            ("inboundAllowAdd", add),
            ("httpsAllow", self.https_allow_from),
            ("httpsAllowAdd", https_add),
        ] {
            if !values.is_empty() {
                ensure!(
                    field == "allow" || values.len() <= 50,
                    "at most 50 addresses per source list"
                );
                body[field] = json!(values);
            }
        }
        ensure!(
            body["mode"] != "environment" || body.as_object().unwrap().len() == 1,
            "environment mode must be used alone"
        );
        Ok(body)
    }

    pub fn apply(self, request: impl serde::Serialize) -> Result<Value> {
        let mut request = serde_json::to_value(request)?;
        let policy = self.body(vec![], vec![])?;
        if policy != json!({}) {
            request["network"] = policy;
        }
        Ok(request)
    }
}

#[derive(Subcommand)]
pub enum Network {
    /// Show current settings and enforcement status.
    Get { id: String },
    /// Change only the specified settings.
    Set {
        id: String,
        #[arg(value_parser=["open","deny","allow","environment"],conflicts_with="network")]
        mode: Option<String>,
        #[command(flatten)]
        policy: Box<Policy>,
        #[arg(long, conflicts_with = "allow_from")]
        add_allow_from: Vec<String>,
        #[arg(long,conflicts_with_all=["https_allow_from","clear_https_allow"])]
        add_https_allow_from: Vec<String>,
        /// Wait for confirmation instead of returning a pending policy.
        #[arg(long)]
        wait: bool,
        #[arg(long, default_value_t = 120)]
        timeout: u64,
    },
}

const INCLUDE: [(&str, &str); 1] = [("include", "inboundAllow,httpsAllow,access")];

impl Network {
    pub fn scope(&self) -> &'static str {
        match self {
            Self::Get { .. } => "sandbox.read",
            Self::Set { .. } => "network.write",
        }
    }

    pub async fn run(self, client: &Client, api: &Api<'_>, json: bool) -> Result<()> {
        let id = match &self {
            Self::Get { id } | Self::Set { id, .. } => crate::context::resolve(id)?,
        };
        let path = ["sandboxes", &id, "network"];
        let read = || client.get_json::<Value, _>(&path, &INCLUDE);
        let response = match self {
            Self::Get { .. } => read().await?,
            Self::Set {
                mode,
                mut policy,
                add_allow_from,
                add_https_allow_from,
                wait,
                timeout: seconds,
                ..
            } => {
                policy.network = mode.or(policy.network.take());
                let body = policy.body(add_allow_from, add_https_allow_from)?;
                ensure!(body != json!({}), "specify at least one network setting");
                let result = api
                    .request(reqwest::Method::PUT, &path)?
                    .query(&INCLUDE)
                    .header("Content-Type", "application/json")
                    .body(body.to_string())
                    .send()
                    .await?
                    .error_for_status()?;
                ensure!(result.status().is_success(), "network update refused");
                let mut data: Value = serde_json::from_slice(&result.bytes().await?)?;
                if wait {
                    timeout(Duration::from_secs(seconds), async {
                        while data["network"]["status"] == "pending" {
                            sleep(Duration::from_secs(2)).await;
                            data = read().await?;
                        }
                        ensure!(
                            matches!(
                                data["network"]["status"].as_str(),
                                Some("enforced" | "none")
                            ),
                            "network enforcement not confirmed"
                        );
                        Ok::<_, anyhow::Error>(())
                    })
                    .await
                    .context("timed out waiting for network enforcement")??;
                }
                data
            }
        };
        if json {
            println!("{response}");
        } else {
            println!("{}", serde_json::to_string_pretty(&response["network"])?);
        }
        Ok(())
    }
}
