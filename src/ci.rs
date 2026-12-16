use crate::{
    auth::{Api, send},
    org,
};
use anyhow::{Context, Result, ensure};
use boat_sdk::Client;
use clap::{Args, Subcommand};
use reqwest::Method;
use serde_json::{Value, json};
use std::{
    io::{self, Write},
    time::Duration,
};

#[derive(Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct Ci {
    #[arg(long)]
    account: Option<String>,
    #[arg(long)]
    repo: Option<String>,
    #[arg(long,default_value="all",value_parser=["all","active","failed","paused"])]
    state: String,
    #[arg(long,default_value_t=20,value_parser=clap::value_parser!(u16).range(1..=500))]
    limit: u16,
    /// Show setup details and limits alongside jobs.
    #[arg(long, visible_alias = "details")]
    all: bool,
    #[command(subcommand)]
    action: Option<Action>,
}

#[derive(Subcommand)]
enum Action {
    /// Get the GitHub App installation link.
    Connect {
        #[arg(long)]
        account: Option<String>,
    },
    /// Show repositories visible to Boat.
    Repos {
        #[arg(long)]
        account: Option<String>,
    },
    /// Inspect or change the public repository policy.
    Public {
        account: String,
        #[arg(value_parser=["on","off"])]
        state: Option<String>,
        #[arg(long, conflicts_with = "anyone")]
        users: Option<String>,
        /// Allow anyone's runs, including pull requests from forks.
        #[arg(long)]
        anyone: bool,
    },
    Job {
        id: String,
    },
    Logs {
        id: String,
        #[arg(short, long)]
        follow: bool,
    },
}

impl Ci {
    pub fn scope(&self) -> &'static str {
        match self.action {
            Some(Action::Connect { .. } | Action::Public { state: Some(_), .. }) => "account.admin",
            _ => "account.read",
        }
    }

    pub async fn run(
        self,
        client: &Client,
        api: &Api<'_>,
        org: Option<&str>,
        json: bool,
    ) -> Result<()> {
        let post = async |route: &str, mut body: Value| {
            if let Some(name) = org.filter(|s| *s != "personal") {
                body["teamId"] = json!(org::select(
                    &client.list_organizations().await?.orgs,
                    Some(name)
                )?);
            }
            send(api.cli_request(Method::POST, &["ci", route])?, Some(body)).await
        };
        let get = |path: &[&str]| api.cli_request(Method::GET, path);
        let value = match self.action {
            None => {
                let request = get(&["ci"])?
                    .query(&[("state", self.state), ("limit", self.limit.to_string())])
                    .query(&[("account", self.account), ("repo", self.repo)]);
                let data = send(request, None).await?;
                if !json && !self.all && data["jobs"].is_array() {
                    data["jobs"].clone()
                } else {
                    data
                }
            }
            Some(Action::Connect { account }) => {
                let mut body = json!({});
                if let Some(a) = account {
                    body["account"] = json!(a);
                }
                post("connect", body).await?
            }
            Some(Action::Repos { account }) => {
                let data = send(
                    get(&["ci"])?
                        .query(&[("limit", 1)])
                        .query(&[("account", account)]),
                    None,
                )
                .await?;
                data.get("repos")
                    .or_else(|| data.get("repositories"))
                    .cloned()
                    .unwrap_or(data)
            }
            Some(Action::Public {
                account,
                state,
                users,
                anyone,
            }) => {
                let mut body = json!({"account":account});
                if anyone || users.is_some() {
                    ensure!(
                        state.as_deref() == Some("on"),
                        "specify on to change public users"
                    );
                    if let Some(list) = &users {
                        ensure!(
                            list.split(',').all(|s| !s.trim().is_empty()),
                            "use --anyone to clear the user list"
                        );
                    }
                    body["users"] = json!(users.unwrap_or_default());
                }
                if let Some(state) = state {
                    body["allow"] = json!(state == "on");
                } else {
                    body["dryRun"] = json!(true);
                }
                post("public", body).await?
            }
            Some(Action::Job { id }) => send(get(&["ci", "jobs", &id])?, None).await?,
            Some(Action::Logs { id, follow }) => return logs(api, &id, follow, json).await,
        };
        if json {
            println!("{value}");
        } else {
            println!("{value:#}");
        }
        Ok(())
    }
}

async fn logs(api: &Api<'_>, id: &str, follow: bool, json: bool) -> Result<()> {
    let mut previous = String::new();
    loop {
        let data = send(
            api.cli_request(Method::GET, &["ci", "jobs", id, "logs"])?,
            None,
        )
        .await?;
        if json {
            println!("{data}");
        } else {
            let log = ["logs", "log", "text", "content"]
                .iter()
                .find_map(|key| data[key].as_str())
                .context("missing job logs")?;
            print!("{}", log.strip_prefix(&previous).unwrap_or(log));
            io::stdout().flush()?;
            previous = log.into();
        }
        if !follow
            || data["done"] == true
            || data["complete"] == true
            || data["status"] == "completed"
            || data["job"]["status"] == "completed"
        {
            break;
        }
        ensure!(
            data["done"] == false
                || data["complete"] == false
                || data["status"] == "running"
                || data["job"]["status"] == "in_progress",
            "missing running job status"
        );
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    Ok(())
}
