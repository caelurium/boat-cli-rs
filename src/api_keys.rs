use anyhow::Result;
use boat_sdk::{
    Client,
    api_keys::{
        ResourceScope,
        models::{ApiKey, ApiKeySecretResponse},
    },
};
use clap::{Args, Subcommand};
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Subcommand)]
pub enum Action {
    /// Issue a key. Save the secret printed by this command.
    Create(Create),
    /// Show key metadata without secrets.
    List {
        /// Include platform-managed machine keys.
        #[arg(long)]
        all: bool,
    },
    /// Show request totals and resources created by a key.
    Usage {
        id: String,
        #[arg(long)]
        verbose: bool,
    },
    /// Replace the secret and print its replacement once.
    Rotate { id: String },
    /// Revoke the key immediately.
    Revoke { id: String },
}

#[derive(Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Create {
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    /// Lifetime, e.g. 1h, 30d or never.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    ttl: Option<String>,
    #[arg(long,required_unless_present="actions",conflicts_with="actions",value_parser=["read-only","full-sandbox","ci","evals","admin"])]
    #[serde(skip_serializing_if = "Option::is_none")]
    preset: Option<String>,
    #[arg(long,value_delimiter=',',required_unless_present="preset",value_parser=clap::builder::NonEmptyStringValueParser::new())]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    actions: Vec<String>,
    #[arg(long="sandbox",visible_alias="box",value_name="ID",value_parser=crate::context::resolve)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    sandbox_ids: Vec<String>,
    #[arg(long="env",value_name="ID",value_parser=clap::builder::NonEmptyStringValueParser::new())]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    environment_ids: Vec<String>,
}

fn resources(scope: &ResourceScope) -> Value {
    match scope {
        ResourceScope::Wildcard(_) => json!("*"),
        ResourceScope::Ids(ids) => json!(ids),
    }
}

fn metadata(key: &ApiKey) -> Value {
    json!({"id":key.id,"name":key.name,"keyPrefix":key.key_prefix,"keyLastFour":key.key_last_four,
        "sandboxId":key.sandbox_id,"createdAt":key.created_at,"lastUsedAt":key.last_used_at,
        "expiresAt":key.expires_at,"expired":key.expired,"expiringSoon":key.expiring_soon,
        "usage":{"requests":key.usage.requests,"windowDays":key.usage.window_days},
        "resources":{"total":key.resources.total,"sandboxes":key.resources.sandboxes,"agents":key.resources.agents},
        "scope":key.scope.as_ref().map(|s|json!({"actions":s.actions,"sandboxes":s.sandboxes.as_ref().map(resources),
            "environments":s.environments.as_ref().map(resources),"expiresAt":s.expires_at}))})
}

fn issued(response: ApiKeySecretResponse, json: bool) {
    let secret = response.secret.expose_secret();
    if json {
        println!(
            "{}",
            json!({"apiKey":metadata(&response.api_key),"secret":secret})
        );
    } else {
        eprintln!("Key ID: {}", response.api_key.id);
        println!("{secret}");
    }
}

impl Action {
    pub fn scope(&self) -> &'static str {
        match self {
            Self::List { .. } | Self::Usage { .. } => "account.read",
            _ => "account.admin",
        }
    }
    pub async fn run(self, client: &Client, json: bool) -> Result<()> {
        match self {
            // The SDK's preset enum predates the evals preset.
            Self::Create(request) => issued(
                client.post_json(&["api-keys", "scoped"], &request).await?,
                json,
            ),
            Self::Rotate { id } => issued(client.rotate_api_key(&id).await?, json),
            Self::Revoke { id } => {
                client.revoke_api_key(&id).await?;
                if json {
                    println!("{}", json!({"id":id,"revoked":true}));
                } else {
                    println!("Revoked {id}");
                }
            }
            Self::List { all } => {
                let rows = client.api_keys().await?.api_keys;
                let keys = rows.iter().filter(|k| all || k.sandbox_id.is_none());
                if json {
                    println!("{}", Value::Array(keys.map(metadata).collect()));
                } else {
                    println!("ID\tNAME\tKEY\tEXPIRES\tLAST USED");
                    for k in keys {
                        println!(
                            "{}\t{}\t{}…{}\t{}\t{}",
                            k.id,
                            k.name,
                            k.key_prefix,
                            k.key_last_four,
                            k.expires_at.as_deref().unwrap_or("never"),
                            k.last_used_at.as_deref().unwrap_or("-")
                        );
                    }
                }
            }
            Self::Usage { id, verbose } => {
                let usage = client.api_key_usage(&id).await?;
                let k = usage.api_key;
                if json {
                    let mut value = metadata(&k);
                    value["createdResources"]=Value::Array(usage.created_resources.iter().map(|r|json!({"kind":r.kind,"id":r.id,"name":r.name,"state":r.state,"createdAt":r.created_at})).collect());
                    println!("{value}");
                } else {
                    println!(
                        "{id}  {} requests in {} days  {} sandboxes  {} agents",
                        k.usage.requests,
                        k.usage.window_days,
                        k.resources.sandboxes,
                        k.resources.agents
                    );
                    if verbose {
                        for r in usage.created_resources {
                            println!("{}\t{}\t{}\t{}", r.kind, r.id, r.name, r.state);
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
