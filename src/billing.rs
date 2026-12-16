use crate::{
    auth::{self, Api},
    org,
};
use anyhow::{Context, Result, ensure};
use boat_sdk::Client;
use clap::Subcommand;
use reqwest::Method;
use serde_json::{Value, json};

#[derive(Subcommand)]
pub enum Plan {
    Status,
    /// List tiers, or start/change a subscription with --yes.
    #[command(name = "plan")]
    Subscription {
        tier: Option<String>,
        #[arg(long, requires = "tier")]
        move_personal: bool,
        #[arg(long, required_if_eq("move_personal", "true"))]
        yes: bool,
    },
    /// Get a Stripe billing portal link.
    Portal,
    /// Cancel the personal plan at the end of its paid period.
    Cancel {
        #[arg(long)]
        keep_disks: bool,
        #[arg(long, required = true)]
        yes: bool,
    },
    /// Choose how starts beyond the plan limit are paid for.
    ExtraStarts {
        #[arg(value_parser=["fail","wallet","invoice","on","off"])]
        state: String,
        #[arg(long, required = true)]
        yes: bool,
    },
    #[command(skip)]
    Wallet(Wallet),
}

#[derive(Subcommand)]
pub enum Wallet {
    Status,
    /// Create a checkout link for a wallet top-up.
    Pay {
        #[arg(value_parser=clap::value_parser!(u32).range(15..=100000))]
        dollars: u32,
    },
    /// Automatically charge the saved card when low. Use off to disable.
    AutoTopUp {
        amount: String,
    },
    /// Get a checkout link to manage the saved card.
    Card,
}

async fn limits(api: &Api<'_>) -> Result<Value> {
    auth::send(
        api.cli_request(Method::GET, &["limits"])?
            .query(&[("include", "features")]),
        None,
    )
    .await
}

pub async fn run(
    client: &Client,
    api: &Api<'_>,
    scope: Option<&str>,
    action: Plan,
    all: bool,
    json: bool,
) -> Result<()> {
    let team = match scope {
        Some(name) if name != "personal" => Some(org::select(
            &client.list_organizations().await?.orgs,
            Some(name),
        )?),
        _ => None,
    };
    let query = [("teamId", team.as_deref())];
    let post = async |path: &[&str], mut body: Value| {
        if let Some(id) = &team {
            body["teamId"] = json!(id);
        }
        auth::send(api.cli_request(Method::POST, path)?, Some(body)).await
    };
    let result = match action {
        Plan::Status | Plan::Wallet(Wallet::Status) => {
            let wallet = auth::send(
                api.cli_request(Method::GET, &["billing", "wallet"])?
                    .query(&query),
                None,
            )
            .await?;
            if matches!(action, Plan::Wallet(_)) {
                wallet
            } else {
                let l = limits(api).await?;
                if all {
                    json!({"limits":l,"wallet":wallet})
                } else {
                    json!({"plan":l["sandboxPlanKey"],"status":l["subscriptionStatus"],"periodEnd":l["subscriptionCurrentPeriodEnd"],"active":l["activeSandboxes"],"maxActive":l["maxActiveSandboxes"],"wallet":wallet})
                }
            }
        }
        Plan::Subscription {
            tier,
            yes,
            move_personal,
        } => {
            let l = limits(api).await?;
            let tiers = l["sandboxPlanTiers"]
                .as_array()
                .context("plan tiers unavailable")?;
            if let Some(tier) = tier {
                ensure!(yes, "pass --yes to change your subscription");
                let selected = tiers
                    .iter()
                    .find(|t| {
                        t["key"] == tier
                            || t["dollars"].as_u64().is_some_and(|n| n.to_string() == tier)
                    })
                    .context("unknown tier; run boatr billing plan")?;
                let key = selected["key"].as_str().context("missing plan key")?;
                let mut body = json!({"kind":"subscription","tier":key});
                if move_personal {
                    ensure!(
                        team.is_some() && l["hasSubscription"] == false,
                        "--move-personal requires an organization's first plan"
                    );
                    body["movePersonal"] = json!(true);
                }
                post(&["billing", "checkout"], body).await?
            } else {
                json!(tiers)
            }
        }
        Plan::Portal => {
            auth::send(
                api.cli_request(Method::POST, &["billing", "portal"])?
                    .query(&query),
                None,
            )
            .await?
        }
        Plan::Cancel { keep_disks, .. } => {
            ensure!(
                team.is_none(),
                "use billing portal to cancel an organization plan"
            );
            post(&["billing", "cancel-plan"], json!({"keepDisks":keep_disks})).await?
        }
        Plan::ExtraStarts { state, .. } => {
            let mut body = json!({"source":"cli"});
            if state != "fail" {
                body["enabled"] = json!(matches!(state.as_str(), "on" | "invoice"));
            }
            if !matches!(state.as_str(), "on" | "off") {
                body["mode"] = json!(state);
            }
            post(&["billing", "keep-going"], body).await?
        }
        Plan::Wallet(Wallet::Pay { dollars }) => {
            post(&["billing", "wallet", "pay"], json!({"dollars":dollars})).await?
        }
        Plan::Wallet(Wallet::Card) => post(&["billing", "wallet", "cards"], json!({})).await?,
        Plan::Wallet(Wallet::AutoTopUp { amount }) => {
            let body = if amount == "off" {
                json!({"enabled":false})
            } else {
                let n = amount
                    .parse::<u32>()
                    .context("expected whole dollars or off")?;
                ensure!(
                    (15..=100000).contains(&n),
                    "amount must be 15 to 100000 dollars"
                );
                json!({"enabled":true,"amountDollars":n})
            };
            post(&["billing", "wallet", "auto-top-up"], body).await?
        }
    };
    if json {
        println!("{result}");
    } else if let Some(link) = ["url", "checkoutUrl", "portalUrl"]
        .iter()
        .find_map(|k| result[k].as_str())
    {
        println!("{link}");
    } else {
        println!("{result:#}");
    }
    Ok(())
}
