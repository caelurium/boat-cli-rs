use crate::auth::Api;
use anyhow::{Context, Result, ensure};
use boat_sdk::{
    Client,
    account::models::{ActiveOrgUpdateRequest, Org as Wallet, UpdateOrganizationRequest},
};
use clap::Subcommand;
use reqwest::Method;
use serde_json::{Value, json};

#[derive(Subcommand)]
pub enum Org {
    /// Show the effective wallet, honoring --org.
    Status,
    /// List memberships and the account's active wallet.
    List,
    /// Change the account-wide default wallet by name, ID or personal.
    Switch { wallet: String },
    /// Create a shared organization.
    Create { name: String },
    /// List members and pending invitations.
    Members,
    /// Invite a member by email.
    Invite { email: String },
    /// Transfer ownership to another member. You become a member.
    Transfer { member: String },
    /// Move personal sandboxes and billing into this organization, ending the personal plan.
    Migrate {
        #[arg(long, required = true)]
        yes: bool,
    },
    /// Delete an organization you own with no other members.
    Delete {
        #[arg(long, required = true)]
        yes: bool,
    },
    /// Show or change the default for future sandboxes.
    DefaultVisibility {
        #[arg(value_parser=["shared","private"])]
        visibility: Option<String>,
    },
}

pub fn select(wallets: &[Wallet], scope: Option<&str>) -> Result<String> {
    let mut matches = wallets.iter().filter(|w| match scope {
        None => w.active,
        Some("personal") => w.kind == "personal",
        Some(id) => w.id == id || w.name == id,
    });
    let wallet = matches
        .next()
        .context("no matching wallet; use boatr org list")?;
    ensure!(
        matches.next().is_none(),
        "ambiguous organization; use its ID"
    );
    Ok(wallet.id.clone())
}

fn show(value: Value, json: bool) {
    if json {
        println!("{value}");
    } else {
        println!("{value:#}");
    }
}

async fn team(api: &Api<'_>, path: &[&str], body: Option<Value>) -> Result<Value> {
    let method = if body.is_some() {
        Method::POST
    } else {
        Method::GET
    };
    crate::auth::send(api.cli_request(method, path)?, body).await
}

impl Org {
    pub async fn run(
        self,
        client: &Client,
        api: &Api<'_>,
        scope: Option<&str>,
        json: bool,
    ) -> Result<()> {
        match self {
            Self::Switch { wallet } => {
                let active = client
                    .set_active_organization(&ActiveOrgUpdateRequest {
                        org: (wallet != "personal").then_some(wallet),
                    })
                    .await?
                    .active;
                if json {
                    println!(
                        "{}",
                        json!({"id":active.id,"name":active.name,"type":active.kind})
                    );
                } else {
                    println!("Active wallet: {} ({})", active.name, active.id);
                }
                return Ok(());
            }
            Self::Create { name } => {
                let data = team(api, &["teams"], Some(json!({"name":name}))).await?;
                show(
                    json!({"id":data["team"]["id"].as_str().or(data["id"].as_str()),"name":name}),
                    json,
                );
                return Ok(());
            }
            _ => {}
        }
        let wallets = client.list_organizations().await?.orgs;
        if matches!(self, Self::Status | Self::List) {
            let mut rows = wallets;
            let status = matches!(self, Self::Status);
            if status {
                let id = select(&rows, scope)?;
                rows.retain(|w| w.id == id);
            }
            if json {
                let rows:Vec<_>=rows.iter().map(|w|json!({"id":w.id,"name":w.name,"type":w.kind,
                    "role":w.role,"memberCount":w.member_count,"active":w.active,"subscriptionStatus":w.subscription_status})).collect();
                println!(
                    "{}",
                    if status {
                        rows[0].clone()
                    } else {
                        Value::Array(rows)
                    }
                );
            } else {
                println!("ID\tNAME\tROLE\tMEMBERS\tDEFAULT");
                for w in rows {
                    println!(
                        "{}\t{}\t{}\t{}\t{}",
                        w.id,
                        w.name,
                        w.role,
                        w.member_count,
                        if w.active { "*" } else { "" }
                    );
                }
            }
            return Ok(());
        }
        let id = select(&wallets, scope)?;
        ensure!(
            wallets.iter().any(|w| w.id == id && w.kind == "org"),
            "select a shared organization with --org"
        );
        match self {
            Self::Transfer { member } => {
                let data = team(api, &["teams", &id], None).await?;
                let mut matches = data["members"]
                    .as_array()
                    .context("missing member list")?
                    .iter()
                    .filter(|row| {
                        ["id", "login", "email", "name"]
                            .iter()
                            .any(|field| row[field] == member)
                    });
                let target = matches
                    .next()
                    .context("no matching member; run boatr org members")?;
                ensure!(
                    matches.next().is_none(),
                    "ambiguous member; specify a member ID"
                );
                let member_id = target["id"].as_str().context("missing member ID")?;
                team(
                    api,
                    &["teams", &id, "transfer"],
                    Some(json!({"memberId":member_id})),
                )
                .await?;
                show(json!({"org":id,"owner":member_id}), json);
            }
            Self::Delete { .. } => {
                crate::auth::send(api.cli_request(Method::DELETE, &["teams", &id])?, None).await?;
                show(json!({"deleted":id}), json);
            }
            Self::Migrate { .. } => {
                let result =
                    team(api, &["billing", "move-to-org"], Some(json!({"teamId":id}))).await?;
                show(result, json);
            }
            Self::Members => {
                let data = team(api, &["teams", &id], None).await?;
                show(
                    json!({"org":id,"members":data["members"],"invites":data["invites"]}),
                    json,
                );
            }
            Self::Invite { email } => {
                team(
                    api,
                    &["teams", &id, "invites"],
                    Some(json!({"email":email})),
                )
                .await?;
                show(json!({"org":id,"email":email}), json);
            }
            Self::DefaultVisibility { visibility } => {
                let private = if let Some(mode) = visibility {
                    let result = client
                        .update_organization(
                            &id,
                            &UpdateOrganizationRequest {
                                name: None,
                                new_sandboxes_private: Some(mode == "private"),
                            },
                        )
                        .await?;
                    ensure!(
                        result.success != Some(false) && result.ok != Some(false),
                        "visibility change refused"
                    );
                    result.new_sandboxes_private.unwrap_or(mode == "private")
                } else {
                    team(api, &["teams", &id], None).await?["team"]["newSandboxesPrivate"]
                        .as_bool()
                        .context("missing organization visibility")?
                };
                show(
                    json!({"org":id,"defaultVisibility":if private{"private"}else{"shared"}}),
                    json,
                );
            }
            _ => unreachable!(),
        }
        Ok(())
    }
}
