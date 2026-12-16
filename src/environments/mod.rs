mod output;

use std::{collections::HashSet, fs, io, path::PathBuf};

use anyhow::{Context, Result, ensure};
use boat_sdk::{Client, SecretString, environments::models::*};
use clap::{Args, Subcommand};
use serde_json::json;

#[derive(Subcommand)]
pub enum Env {
    /// Seal environment variables and files to key-owned sandboxes.
    Push {
        name: String,
        #[arg(value_parser=crate::context::resolve)]
        sandboxes: Vec<String>,
    },
    /// List environments and their versions.
    List,
    /// Show settings, repositories and secret names without values.
    Info { name: String },
    /// Create an empty environment.
    New {
        name: String,
        #[arg(long)]
        safe_for_third_parties: Option<bool>,
    },
    /// Show or update organization member access.
    Access {
        name: String,
        #[command(flatten)]
        access: crate::ai::Access,
    },
    /// Rename an environment.
    Rename { name: String, new_name: String },
    /// Set the default for new sandboxes.
    Default { name: String },
    /// Delete an environment. Existing sandboxes keep their pinned versions.
    Rm {
        name: String,
        #[arg(long, required = true)]
        yes: bool,
    },
    /// Change what new sandboxes receive.
    Set {
        name: String,
        #[command(flatten)]
        network: Box<crate::network::Policy>,
        #[command(flatten)]
        settings: Settings,
    },
    /// Set a variable. Use KEY or KEY=- to read its value from stdin.
    SetVar {
        name: String,
        #[arg(value_name = "KEY=VALUE")]
        assignment: String,
    },
    /// Remove a variable.
    RmVar { name: String, key: String },
    /// Write a secret file from stdin or --from.
    SetFile {
        name: String,
        /// Path relative to the sandbox workspace.
        path: String,
        #[arg(long, value_name = "LOCAL_FILE")]
        from: Option<PathBuf>,
    },
    /// Remove a secret file.
    RmFile { name: String, path: String },
    /// Attach a GitHub repository or change its branch.
    AddRepo {
        name: String,
        #[arg(value_name = "OWNER/REPO")]
        repo: String,
        #[arg(long)]
        branch: Option<String>,
    },
    /// Detach a GitHub repository.
    RmRepo {
        name: String,
        #[arg(value_name = "OWNER/REPO")]
        repo: String,
    },
    /// Apply the latest version to existing sandboxes.
    Upgrade {
        name: String,
        /// Limit the upgrade to these sandbox IDs. Omit to upgrade all.
        #[arg(long = "sandbox", value_name = "ID")]
        sandboxes: Vec<String>,
    },
}

#[derive(Args)]
#[group(multiple = true)]
pub struct Settings {
    /// Withhold repositories, secrets and credentials regardless of other flags.
    #[arg(long)]
    safe_for_third_parties: Option<bool>,
    #[arg(long)]
    github: Option<bool>,
    #[arg(long)]
    secrets: Option<bool>,
    #[arg(long)]
    boat_credentials: Option<bool>,
    #[arg(long)]
    agents_credentials: Option<bool>,
    /// Profile name or ID, or "default" to clear the override.
    #[arg(long)]
    credential_profile: Option<String>,
    #[arg(long)]
    proxy_ai_credentials: Option<bool>,
}

impl From<Settings> for UpdateSandboxEnvironmentRequest {
    fn from(s: Settings) -> Self {
        Self {
            safe_for_third_parties: s.safe_for_third_parties,
            pass_github: s.github,
            pass_secrets: s.secrets,
            pass_sandbox_credentials: s.boat_credentials,
            pass_agents_credentials: s.agents_credentials,
            credential_profile_id: s.credential_profile.map(|p| (p != "default").then_some(p)),
            proxy_ai_credentials: s.proxy_ai_credentials,
            ..Default::default()
        }
    }
}

impl Env {
    pub fn needs_lookup(&self) -> bool {
        !matches!(self, Self::List | Self::New { .. })
    }

    pub fn scope(&self) -> &'static str {
        match self {
            Self::Push { .. } | Self::List | Self::Info { .. } => "environment.read",
            _ => "environment.write",
        }
    }

    pub async fn run(
        self,
        client: &Client,
        api: &crate::auth::Api<'_>,
        org: Option<&str>,
        json: bool,
    ) -> Result<()> {
        let name = match &self {
            Self::Push { .. } => unreachable!(),
            Self::List => {
                let result = client.environments(org).await?;
                output::list(&result.environments, json);
                return Ok(());
            }
            Self::New {
                name,
                safe_for_third_parties,
            } => {
                let mut body = json!({"name":name});
                if let Some(safe) = safe_for_third_parties {
                    body["safeForThirdParties"] = json!(safe);
                }
                crate::auth::send(
                    api.request(reqwest::Method::POST, &["environments"])?
                        .query(&[("org", org)]),
                    Some(body),
                )
                .await?;
                output::changed(name, None, json);
                return Ok(());
            }
            Self::Info { name }
            | Self::Access { name, .. }
            | Self::Rename { name, .. }
            | Self::Default { name }
            | Self::Rm { name, .. }
            | Self::Set { name, .. }
            | Self::SetVar { name, .. }
            | Self::RmVar { name, .. }
            | Self::SetFile { name, .. }
            | Self::RmFile { name, .. }
            | Self::AddRepo { name, .. }
            | Self::RmRepo { name, .. }
            | Self::Upgrade { name, .. } => name.clone(),
        };
        let env = client
            .environments(org)
            .await?
            .environments
            .into_iter()
            .find(|e| e.name == name)
            .with_context(|| format!("environment {name:?} not found"))?;
        let id = &env.id;
        let change = match self {
            Self::List | Self::New { .. } | Self::Push { .. } => unreachable!(),
            Self::Info { .. } => return output::info(&env, json),
            Self::Rename { new_name, .. } => {
                let body = UpdateSandboxEnvironmentRequest {
                    name: Some(new_name.clone()),
                    ..Default::default()
                };
                return update(client, id, &new_name, body, json).await;
            }
            Self::Default { .. } => {
                let body = UpdateSandboxEnvironmentRequest {
                    is_default: Some(true),
                    ..Default::default()
                };
                return update(client, id, &name, body, json).await;
            }
            Self::Access { access, .. } => {
                ensure!(
                    org.is_some_and(|o| o != "personal"),
                    "specify an organization with --org"
                );
                if let Some(change) = access.change(env.access.as_ref())? {
                    return update(
                        client,
                        id,
                        &name,
                        UpdateSandboxEnvironmentRequest {
                            access: Some(change),
                            ..Default::default()
                        },
                        json,
                    )
                    .await;
                }
                let current = env.access.context("access settings unavailable")?;
                println!(
                    "{}",
                    json!({"restricted":current.restricted,"members":current.members})
                );
                return Ok(());
            }
            Self::Set {
                settings, network, ..
            } => {
                let mut body = network.apply(UpdateSandboxEnvironmentRequest::from(settings))?;
                ensure!(body != json!({}), "provide at least one setting");
                if !body["network"].is_null() {
                    let policy = &mut body["network"];
                    ensure!(
                        policy["mode"] != "environment",
                        "choose open, deny or allow for environment defaults"
                    );
                    if !policy["mode"].is_null() && policy["allow"].is_null() {
                        policy["allow"] = json!([]);
                    }
                    let result = crate::auth::send(
                        api.request(reqwest::Method::PUT, &["environments", id])?
                            .query(&[("include", "inboundAllow,httpsAllow")]),
                        Some(body.clone()),
                    )
                    .await?;
                    let saved = &result["environment"]["network"];
                    for (key, expected) in body["network"].as_object().unwrap() {
                        ensure!(
                            saved[key] == *expected,
                            "server did not confirm environment network setting {key}"
                        );
                    }
                } else {
                    crate::auth::send(
                        api.request(reqwest::Method::PUT, &["environments", id])?,
                        Some(body),
                    )
                    .await?;
                }
                output::changed(&name, None, json);
                return Ok(());
            }
            Self::Rm { .. } => {
                ensure!(
                    client.delete_environment(id).await?.success,
                    "environment deletion failed"
                );
                output::changed(&name, None, json);
                return Ok(());
            }
            Self::SetVar { assignment, .. } => {
                let (key, input) = assignment.split_once('=').unwrap_or((&assignment, "-"));
                ensure!(!key.is_empty(), "variable name is required");
                let value = if input == "-" {
                    let mut value = io::read_to_string(io::stdin())?;
                    if value.ends_with('\n') {
                        value.pop();
                        if value.ends_with('\r') {
                            value.pop();
                        }
                    }
                    value
                } else {
                    input.to_owned()
                };
                client
                    .set_environment_var(
                        id,
                        key,
                        &SetEnvironmentVarRequest {
                            value: SecretString::new(value),
                        },
                    )
                    .await?
            }
            Self::RmVar { key, .. } => client.delete_environment_var(id, &key).await?,
            Self::SetFile { path, from, .. } => {
                let value = match from {
                    Some(file) => fs::read_to_string(&file)
                        .with_context(|| format!("read {}", file.display()))?,
                    None => io::read_to_string(io::stdin())?,
                };
                client
                    .set_environment_secret_file(
                        id,
                        &SetEnvironmentSecretFileRequest {
                            path,
                            contents: SecretString::new(value),
                        },
                    )
                    .await?
            }
            Self::RmFile { path, .. } => client.delete_environment_secret_file(id, &path).await?,
            Self::AddRepo { repo, branch, .. } => {
                let repository_id = repo_id(client, &repo).await?;
                client
                    .add_environment_repo(
                        id,
                        org,
                        &AddEnvironmentRepoRequest {
                            repository_id,
                            base_branch: branch,
                        },
                    )
                    .await?
            }
            Self::RmRepo { repo, .. } => {
                let selected = env
                    .selected_repositories
                    .iter()
                    .flatten()
                    .find(|r| {
                        r.full_name
                            .as_deref()
                            .is_some_and(|s| s.eq_ignore_ascii_case(&repo))
                    })
                    .and_then(|r| r.database_id.as_deref())
                    .context("repository not attached to this environment")?;
                client.delete_environment_repo(id, selected, org).await?
            }
            Self::Upgrade { sandboxes, .. } => {
                let body = UpgradeSandboxEnvironmentRequest {
                    agent_ids: (!sandboxes.is_empty()).then_some(sandboxes),
                };
                let result = client.upgrade_environment(id, org, &body).await?;
                if json {
                    println!(
                        "{}",
                        json!({"name":name,"upgraded":result.upgraded,"failed":result.failed,
                        "upgradedLive":result.upgraded_live,"upgradedStopped":result.upgraded_stopped,
                        "latestVersionId":result.latest_version_id})
                    );
                } else {
                    println!(
                        "{name}: {} upgraded, {} failed",
                        result.upgraded, result.failed
                    );
                }
                ensure!(
                    result.success && result.failed == 0,
                    "environment upgrade incomplete"
                );
                return Ok(());
            }
        };
        ensure!(change.success, "environment change failed");
        output::changed(&name, change.version_number, json);
        Ok(())
    }
}

async fn update(
    client: &Client,
    id: &str,
    name: &str,
    body: UpdateSandboxEnvironmentRequest,
    json: bool,
) -> Result<()> {
    let result = client.update_environment(id, &body).await?;
    ensure!(result.success, "environment update failed");
    output::changed(
        name,
        result.environment.and_then(|e| e.latest_version_number),
        json,
    );
    Ok(())
}

async fn repo_id(client: &Client, name: &str) -> Result<String> {
    let mut query = ReposQuery {
        q: Some(name.to_owned()),
        ..Default::default()
    };
    let mut seen = HashSet::new();
    loop {
        let page = client.repos(&query).await?;
        for repo in page
            .installations
            .into_iter()
            .filter_map(|i| i.repositories)
            .flatten()
        {
            if repo
                .full_name
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(name))
            {
                return repo
                    .database_id
                    .context("Boat returned no repository database ID");
            }
        }
        let Some(info) = page.page_info.filter(|p| p.has_more) else {
            anyhow::bail!("repository {name:?} not available to Boat")
        };
        let cursor = info.next_cursor.context("missing repository page cursor")?;
        ensure!(
            seen.insert(cursor.clone()),
            "repeated repository page cursor"
        );
        query.cursor = Some(cursor);
    }
}
