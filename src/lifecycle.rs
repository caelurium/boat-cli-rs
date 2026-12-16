use std::collections::{BTreeMap, HashSet};

use anyhow::{Context, Result, ensure};
use boat_sdk::{
    Client,
    sandbox::{AutoStop, SandboxListQuery, UsageWindow},
};
use clap::Args;
use serde_json::{Value, json};

#[derive(Args)]
#[group(required = true, multiple = false)]
pub struct Lifetime {
    /// Set remaining lifetime in whole hours (1–720).
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=720))]
    hours: Option<u32>,
    /// Set remaining lifetime in seconds (1–2592000).
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=2592000))]
    ttl: Option<u32>,
    /// Keep running until explicitly stopped.
    #[arg(long)]
    no_auto_stop: bool,
}

impl Lifetime {
    pub fn auto_stop(self) -> AutoStop {
        match self.hours.map(|hours| hours * 3600).or(self.ttl) {
            Some(seconds) => AutoStop::AfterSeconds(seconds),
            None => AutoStop::Disabled,
        }
    }
}

#[derive(Args)]
pub struct Labels {
    /// Repeat to specify multiple labels.
    #[arg(long = "label", value_name = "KEY=VALUE", value_parser = parse_label)]
    values: Vec<String>,
}

pub fn parse_label(value: &str) -> Result<String, String> {
    match value.split_once('=') {
        Some((key, _)) if !key.trim().is_empty() => Ok(value.to_owned()),
        _ => Err("expected KEY=VALUE".into()),
    }
}

pub async fn matching(client: &Client, label: String) -> Result<Vec<String>> {
    let (key, value) = label.split_once('=').context("expected KEY=VALUE")?;
    let mut query = SandboxListQuery {
        labels: vec![label.clone()],
        limit: Some(200),
        ..Default::default()
    };
    let mut seen = HashSet::new();
    let mut ids = Vec::new();
    loop {
        let page = client.list_sandboxes(&query).await?;
        for sandbox in page.sandboxes {
            ensure!(
                sandbox
                    .labels
                    .as_ref()
                    .and_then(|labels| labels.get(key))
                    .is_some_and(|v| v == value),
                "server returned a non-matching sandbox; refusing bulk deletion"
            );
            ids.push(sandbox.id);
        }
        let Some(info) = page.page_info.filter(|p| p.has_more) else {
            break;
        };
        let cursor = info.next_cursor.context("missing next page cursor")?;
        ensure!(seen.insert(cursor.clone()), "repeated page cursor");
        query.cursor = Some(cursor);
    }
    Ok(ids)
}

impl Labels {
    pub fn into_map(self) -> Result<Option<BTreeMap<String, String>>> {
        let mut labels = BTreeMap::new();
        for pair in self.values {
            let (key, value) = pair.split_once('=').context("expected KEY=VALUE")?;
            ensure!(
                labels.insert(key.into(), value.into()).is_none(),
                "duplicate label key: {key}"
            );
        }
        Ok((!labels.is_empty()).then_some(labels))
    }
}

#[derive(Args)]
pub struct List {
    /// Include every state.
    #[arg(long, conflicts_with_all = ["state","filter"])]
    all: bool,
    /// Combine r (running), s (stopped), p (pending), t (stopping), e (error).
    #[arg(long, value_name = "GROUPS", conflicts_with = "state", value_parser = groups)]
    filter: Option<String>,
    /// Exact API states, comma-separated.
    #[arg(long)]
    state: Option<String>,
    /// Exact sandbox name.
    #[arg(long, conflicts_with = "name_prefix")]
    name: Option<String>,
    #[arg(long)]
    name_prefix: Option<String>,
    #[command(flatten)]
    labels: Labels,
    /// Only sandboxes stopped before this ISO 8601 timestamp.
    #[arg(long)]
    stopped_before: Option<String>,
    /// Filter by whether retention removed the sandbox's data.
    #[arg(long)]
    data_expired: Option<bool>,
    /// Sort direction for the API listing.
    #[arg(long, value_parser = ["asc", "desc"])]
    sort: Option<String>,
    /// Maximum total results across pages.
    #[arg(long,value_parser=clap::value_parser!(u32).range(1..))]
    limit: Option<u32>,
    /// Include this month's machine time at list price.
    #[arg(long)]
    cost: bool,
}

const RUNNING: &str = "ready,idle,running";

fn groups(input: &str) -> Result<String, String> {
    let mut groups = Vec::new();
    for letter in input.chars() {
        let states = match letter {
            'r' => RUNNING,
            's' => "archived",
            'p' => "init,provisioning,provisioned,cloning",
            't' => "archiving",
            'e' => "error,cancelled",
            _ => return Err("use r, s, p, t or e, e.g. --filter sr".into()),
        };
        if !groups.contains(&states) {
            groups.push(states);
        }
    }
    if groups.is_empty() {
        return Err("expected at least one state group".into());
    }
    Ok(groups.join(","))
}

impl List {
    pub async fn run(self, client: &Client, json: bool) -> Result<()> {
        let default_running = !self.all
            && self.labels.values.is_empty()
            && self.stopped_before.is_none()
            && self.data_expired.is_none();
        let mut query = SandboxListQuery {
            state: self
                .state
                .or(self.filter)
                .or_else(|| default_running.then(|| RUNNING.into())),
            name: self.name,
            name_prefix: self.name_prefix,
            labels: self.labels.values,
            stopped_before: self.stopped_before,
            data_expired: self.data_expired,
            sort: self.sort,
            include: self.cost.then(|| "cost".into()),
            ..Default::default()
        };
        let mut rows = Vec::new();
        let mut seen = HashSet::new();
        let mut remaining = self.limit.map(|n| n as usize).unwrap_or(usize::MAX);
        if !json {
            println!(
                "ID\tSTATE\tNAME{}",
                if self.cost { "\tMONTH (USD)" } else { "" }
            );
        }
        loop {
            query.limit = self.limit.map(|_| remaining.min(200) as u32);
            let page = client.list_sandboxes(&query).await?;
            for s in page.sandboxes.into_iter().take(remaining) {
                if json {
                    let mut row = crate::summary(&s);
                    if self.cost {
                        row["cost"] = json!(s.cost.map(
                            |c| json!({"since":c.since,"seconds":c.seconds,"dollars":c.dollars})
                        ));
                    }
                    rows.push(row);
                } else {
                    print!("{}\t{}\t{}", s.id, s.state, s.name);
                    if self.cost {
                        match s.cost {
                            Some(c) => print!("\t{:.4}", c.dollars),
                            None => print!("\t-"),
                        }
                    }
                    println!();
                }
                remaining -= 1;
            }
            let Some(info) = page.page_info.filter(|p| p.has_more && remaining > 0) else {
                break;
            };
            let cursor = info.next_cursor.context("missing next page cursor")?;
            ensure!(seen.insert(cursor.clone()), "repeated page cursor");
            query.cursor = Some(cursor);
        }
        if json {
            println!("{}", Value::Array(rows));
        }
        Ok(())
    }
}

pub async fn usage(client: &Client, id: &str, window: UsageWindow, json: bool) -> Result<()> {
    let u = client.sandbox_usage(id, &window).await?;
    if json {
        println!(
            "{}",
            json!({"sandboxId":u.sandbox_id,"sandboxType":u.sandbox_type,
            "billingMultiplier":u.billing_multiplier,"since":u.since,"until":u.until,
            "seconds":u.seconds,"dollars":u.dollars,"secondsPerDollar":u.seconds_per_dollar,
            "running":u.running})
        );
    } else {
        println!(
            "{}  {} ({}x)  {}",
            u.sandbox_id,
            u.sandbox_type,
            u.billing_multiplier,
            if u.running {
                "meter running"
            } else {
                "meter stopped"
            }
        );
        println!("{} to {}", u.since, u.until);
        println!(
            "{} billable seconds  ${:.4} at list price",
            u.seconds, u.dollars
        );
    }
    Ok(())
}

pub async fn limits(client: &Client, all: bool, json: bool) -> Result<()> {
    if json {
        // Keep the complete API response, including plan-specific limits.
        let limits: Value = client.get_json(&["limits"], &()).await?;
        println!("{limits}");
        return Ok(());
    }
    let l = client.limits().await?;
    let plan = l
        .plan_name
        .or(l.plan)
        .or(l.sandbox_plan_key)
        .unwrap_or(l.billing_status);
    let status = if l.can_start {
        "can start"
    } else {
        l.start_blocked_reason
            .as_deref()
            .or(l.blocked_reason.as_deref())
            .unwrap_or("starts blocked")
    };
    println!(
        "{plan}  {}/{} active  {status}",
        l.active_sandboxes, l.max_active_sandboxes
    );
    if !all {
        return Ok(());
    }
    if let Some(starts) = l.starts {
        if starts.unlimited == Some(true) {
            println!("Starts: unlimited");
        }
        for (period, window) in [
            ("minute", starts.minute),
            ("hour", starts.hour),
            ("day", starts.day),
        ] {
            if let Some(w) = window {
                let count = |v: Option<i64>| v.map_or_else(|| "-".into(), |n| n.to_string());
                println!(
                    "Starts/{period}: {} used, {} remaining, {} limit",
                    count(w.used),
                    count(w.remaining),
                    count(w.limit)
                );
            }
        }
    }
    if let Some(plan) = l.plan_included {
        if let Some(hours) = plan.vm_hours_remaining {
            println!("Plan: {hours:.2} VM hours remaining");
        }
        if let Some(end) = plan.period_end {
            println!("Period ends: {end}");
        }
    }
    if let Some(balance) = l.wallet.and_then(|w| w.balance_dollars) {
        println!("Wallet: ${balance:.2}");
    }
    if let Some(cost) = l.next_start_dollars {
        println!("Next start: ${cost:.4}");
    }
    for machine in l.machine_types.unwrap_or_default() {
        let state = if machine.available {
            "available"
        } else {
            machine.reason.as_deref().unwrap_or("unavailable")
        };
        println!("{}: {state}", machine.machine_type);
    }
    for line in [
        l.trial_line,
        l.gift_limit.and_then(|g| g.line.or(g.message)),
        l.contact_message,
    ]
    .into_iter()
    .flatten()
    {
        println!("{line}");
    }
    Ok(())
}
