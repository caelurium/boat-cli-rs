use crate::{
    auth::{self, Api},
    context::resolve,
};
use anyhow::{Context, Result, ensure};
use boat_sdk::{
    Client, SecretString, account::models::ResourceAccessUpdate, ai_credentials::models::*,
};
use clap::{Args, Subcommand};
use serde_json::{Value, json};
use std::io::{self, IsTerminal};

#[derive(Subcommand)]
pub enum Action {
    /// Seal selected local provider credentials to key-owned sandboxes.
    Push {
        #[arg(required=true,value_parser=resolve)]
        sandboxes: Vec<String>,
        #[arg(long)]
        codex_auth: Option<std::path::PathBuf>,
    },
    /// Show credentials by profile, without their values.
    Profiles {
        #[arg(long)]
        org_only: bool,
    },
    #[command(subcommand)]
    Profile(Profile),
    /// Inspect or switch the AI credentials proxy.
    Proxy {
        #[arg(value_parser=["on","off"])]
        state: Option<String>,
    },
    /// Read usage across the account or for one sandbox.
    Usage {
        #[arg(value_parser=resolve)]
        sandbox: Option<String>,
        #[arg(long,value_parser=clap::value_parser!(u16).range(1..))]
        days: Option<u16>,
    },
    Block {
        #[arg(value_parser=resolve)]
        sandbox: String,
    },
    Unblock {
        #[arg(value_parser=resolve)]
        sandbox: String,
    },
    Accounts(Account),
    AddAccount {
        #[command(flatten)]
        target: Account,
        value: Option<String>,
    },
    Switch {
        #[command(flatten)]
        target: Account,
        account: String,
    },
    ForgetAccount {
        #[command(flatten)]
        target: Account,
        account: String,
    },
    /// Sign in to the Antigravity harness inside the sandbox.
    SignIn {
        #[arg(value_parser=["antigravity"])]
        provider: String,
        #[arg(value_parser=resolve)]
        sandbox: String,
        #[arg(long, conflicts_with = "status")]
        code: Option<String>,
        #[arg(long)]
        status: bool,
    },
}

#[derive(Args)]
pub struct Account {
    credential: String,
    #[arg(long)]
    profile: Option<String>,
}

#[derive(Subcommand)]
pub enum Profile {
    New {
        name: String,
        #[arg(long)]
        copy_from: Option<String>,
    },
    Default {
        profile: String,
    },
    Rename {
        profile: String,
        new_name: String,
    },
    Rm {
        profile: String,
    },
    /// Read the secret from stdin when omitted or -.
    SetKey {
        profile: String,
        credential: String,
        value: Option<String>,
    },
    RmKey {
        profile: String,
        credential: String,
    },
    SetApi {
        profile: String,
        name: String,
        #[arg(long)]
        base_url: String,
        #[arg(long)]
        value: Option<String>,
    },
    RmApi {
        profile: String,
        name: String,
    },
    Access {
        profile: String,
        #[command(flatten)]
        access: Access,
    },
}

#[derive(Args)]
#[group(id = "access_change", multiple = false)]
pub struct Access {
    #[arg(long)]
    everyone: bool,
    #[arg(long)]
    only: Option<String>,
    #[arg(long, value_delimiter = ',')]
    add: Vec<String>,
    #[arg(long, value_delimiter = ',')]
    remove: Vec<String>,
}

impl Access {
    pub fn change(
        self,
        current: Option<&boat_sdk::account::models::ResourceAccess>,
    ) -> Result<Option<ResourceAccessUpdate>> {
        let members = if self.everyone {
            None
        } else if let Some(only) = self.only {
            Some(if only.is_empty() {
                vec![]
            } else {
                only.split(',').map(|s| s.trim().to_owned()).collect()
            })
        } else if !self.add.is_empty() || !self.remove.is_empty() {
            let access = current.context("access settings unavailable")?;
            ensure!(
                access.restricted || self.remove.is_empty(),
                "use --only to restrict an open list"
            );
            let mut members = access.members.clone();
            members.retain(|m| !self.remove.contains(m));
            for member in self.add {
                if !members.contains(&member) {
                    members.push(member);
                }
            }
            Some(members)
        } else {
            return Ok(None);
        };
        Ok(Some(ResourceAccessUpdate {
            restricted: members.is_some(),
            members,
        }))
    }
}

fn secret(value: Option<String>) -> Result<SecretString> {
    let value = match value {
        Some(v) if v != "-" => v,
        _ => {
            ensure!(!io::stdin().is_terminal(), "pipe the credential on stdin");
            io::read_to_string(io::stdin())?
                .trim_end_matches(['\r', '\n'])
                .to_owned()
        }
    };
    ensure!(!value.trim().is_empty(), "empty credential");
    Ok(SecretString::new(value))
}

fn summary(p: &CredentialProfile) -> Value {
    json!({"id":p.id,"name":p.name,"isDefault":p.is_default,"owner":p.owner.name,"connected":p.connected,
        "customApis":p.custom_apis,"canManage":p.can_manage,"access":p.access.as_ref().map(|a|json!({"restricted":a.restricted,"members":a.members}))})
}

async fn find(client: &Client, org: Option<&str>, name: Option<&str>) -> Result<CredentialProfile> {
    let mut matches = client
        .list_credential_profiles()
        .await?
        .profiles
        .into_iter()
        .filter(|p| {
            let owner = match org {
                Some(o) => p.owner.id == o || p.owner.name == o,
                None => p.owner.kind != "org",
            };
            owner && name.map_or(p.is_default, |n| p.name == n || p.id == n)
        });
    let profile = matches
        .next()
        .context("no matching credential profile; check boatr ai profiles")?;
    ensure!(
        matches.next().is_none(),
        "ambiguous profile; specify --org and the profile ID"
    );
    Ok(profile)
}

impl Profile {
    async fn run(self, c: &Client, org: Option<&str>) -> Result<Value> {
        let result = match self {
            Self::New { name, copy_from } => {
                c.create_credential_profile(&CreateCredentialProfileRequest {
                    name,
                    copy_from,
                    org: org.map(str::to_owned),
                })
                .await?
            }
            Self::Default { profile } => {
                c.update_credential_profile(
                    &profile,
                    &UpdateCredentialProfileRequest {
                        name: None,
                        is_default: Some(true),
                        access: None,
                    },
                )
                .await?
            }
            Self::Rename { profile, new_name } => {
                c.update_credential_profile(
                    &profile,
                    &UpdateCredentialProfileRequest {
                        name: Some(new_name),
                        is_default: None,
                        access: None,
                    },
                )
                .await?
            }
            Self::Rm { profile } => {
                c.delete_credential_profile(&profile).await?;
                return Ok(json!({"removed":profile}));
            }
            Self::SetKey {
                profile,
                credential,
                value,
            } => {
                c.set_credential_profile_key(
                    &profile,
                    &credential,
                    &SetCredentialKeyRequest {
                        value: secret(value)?,
                        keep_current: None,
                    },
                )
                .await?
            }
            Self::RmKey {
                profile,
                credential,
            } => {
                c.delete_credential_profile_key(&profile, &credential)
                    .await?
            }
            Self::SetApi {
                profile,
                name,
                base_url,
                value,
            } => {
                let url = reqwest::Url::parse(&base_url)?;
                ensure!(
                    url.scheme() == "https"
                        && url.username().is_empty()
                        && url.password().is_none(),
                    "expected an HTTPS base URL without credentials"
                );
                c.set_credential_profile_custom_api(
                    &profile,
                    &name,
                    &SetCustomApiRequest {
                        base_url,
                        value: secret(value)?,
                    },
                )
                .await?
            }
            Self::RmApi { profile, name } => {
                c.delete_credential_profile_custom_api(&profile, &name)
                    .await?
            }
            Self::Access { profile, access } => {
                let p = find(c, org, Some(&profile)).await?;
                let Some(update) = access.change(p.access.as_ref())? else {
                    return Ok(summary(&p)["access"].take());
                };
                c.update_credential_profile(
                    &p.id,
                    &UpdateCredentialProfileRequest {
                        name: None,
                        is_default: None,
                        access: Some(update),
                    },
                )
                .await?
            }
        };
        Ok(summary(&result.profile))
    }
}

fn accounts(result: CredentialAccountsResponse) -> Value {
    Value::Array(
        result
            .accounts
            .iter()
            .map(|a| json!({"id":a.id,"label":a.label,"active":a.active,"addedAt":a.added_at}))
            .collect(),
    )
}

impl Account {
    async fn id(&self, client: &Client, org: Option<&str>) -> Result<String> {
        match &self.profile {
            Some(p) => Ok(p.clone()),
            None => Ok(find(client, org, None).await?.id),
        }
    }
}

impl Action {
    pub fn scope(&self) -> &'static str {
        match self {
            Self::Push { .. } | Self::Usage { sandbox: None, .. } => "account.read",
            Self::Usage { .. } => "sandbox.read",
            Self::SignIn { .. } => "exec",
            _ => "account.admin",
        }
    }
    pub async fn run(self, c: &Client, api: &Api<'_>, org: Option<&str>, json: bool) -> Result<()> {
        let value = match self {
            Self::Profiles { org_only } => Value::Array(
                c.list_credential_profiles()
                    .await?
                    .profiles
                    .iter()
                    .filter(|p| !org_only || p.owner.kind == "org")
                    .map(summary)
                    .collect(),
            ),
            Self::Profile(action) => action.run(c, org).await?,
            Self::Push { .. } => unreachable!(),
            Self::Proxy { state } => {
                let p = match state {
                    Some(s) => {
                        c.update_ai_proxy(org, &UpdateAiProxyRequest { enabled: s == "on" })
                            .await?
                    }
                    None => c.get_ai_proxy(org).await?,
                };
                json!({"enabled":p.enabled,"enabledAt":p.enabled_at,"proxyUrl":p.proxy_url,"accountId":p.account_id})
            }
            Self::Usage { sandbox, days } => match sandbox {
                Some(id) => {
                    c.get_json(&["sandboxes", &id, "ai-usage"], &[("days", days)])
                        .await?
                }
                None => {
                    c.get_json(
                        &["ai-usage"],
                        &GetAiUsageQuery {
                            days: days.map(i64::from),
                            profile: None,
                            org: org.map(str::to_owned),
                        },
                    )
                    .await?
                }
            },
            Self::Block { sandbox } => block(c, &sandbox, true).await?,
            Self::Unblock { sandbox } => block(c, &sandbox, false).await?,
            Self::Accounts(t) => accounts(
                c.list_credential_accounts(&t.id(c, org).await?, &t.credential)
                    .await?,
            ),
            Self::Switch { target: t, account } => accounts(
                c.switch_credential_account(&t.id(c, org).await?, &t.credential, &account)
                    .await?,
            ),
            Self::ForgetAccount { target: t, account } => accounts(
                c.delete_credential_account(&t.id(c, org).await?, &t.credential, &account)
                    .await?,
            ),
            Self::AddAccount { target: t, value } => accounts(
                c.add_credential_account(
                    &t.id(c, org).await?,
                    &t.credential,
                    &SetCredentialKeyRequest {
                        value: secret(value)?,
                        keep_current: None,
                    },
                )
                .await?,
            ),
            Self::SignIn {
                provider,
                sandbox,
                code,
                status,
            } => {
                let mut path = vec!["sandboxes", &sandbox, "ai-sign-in", &provider];
                if code.is_some() {
                    path.push("complete");
                }
                let method = if status {
                    reqwest::Method::GET
                } else {
                    reqwest::Method::POST
                };
                let body = (!status)
                    .then(|| code.map_or_else(|| json!({}), |value| json!({"code":value})));
                auth::send(api.cli_request(method, &path)?, body).await?
            }
        };
        if json {
            println!("{value}");
        } else {
            println!("{value:#}");
        }
        Ok(())
    }
}

async fn block(c: &Client, id: &str, blocked: bool) -> Result<Value> {
    let result = c
        .set_sandbox_ai_access(id, &SetSandboxAiAccessRequest { blocked })
        .await?;
    Ok(json!({"sandboxId":result.sandbox_id,"blocked":result.blocked}))
}
