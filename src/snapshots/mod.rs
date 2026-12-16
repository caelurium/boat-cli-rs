mod pull;
mod sharing;
pub use sharing::visibility;

use std::{collections::HashSet, path::PathBuf};

use anyhow::{Context, Result, ensure};
use boat_sdk::{
    Client,
    snapshots::{
        SnapshotListQuery,
        models::{SavedSnapshot, SavedSnapshotSaveRequest, SnapshotSummary},
    },
};
use clap::{Args, Subcommand};
use serde_json::{Value, json};

#[derive(Args)]
pub struct List {
    /// Restrict results to this sandbox.
    id: Option<String>,
    /// Maximum number of snapshots per page.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
    limit: Option<u32>,
    /// Fetch every page.
    #[arg(long)]
    all: bool,
}

fn summary(s: &SnapshotSummary) -> Value {
    json!({
        "id":s.id, "sandboxId":s.sandbox_id, "status":s.status, "kind":s.kind,
        "generation":s.generation, "chainId":s.chain_id, "createdAt":s.created_at,
        "completedAt":s.completed_at, "sizeBytes":s.size_bytes, "fileCount":s.file_count,
        "contentSizeBytes":s.content_size_bytes, "contentFileCount":s.content_file_count,
        "origin":s.origin
    })
}

fn print_summary(s: &SnapshotSummary) {
    println!("{}\t{}\t{}\t{}", s.id, s.sandbox_id, s.status, s.created_at);
}

impl List {
    pub async fn run(self, client: &Client, json: bool) -> Result<()> {
        let mut query = SnapshotListQuery {
            limit: self.limit,
            ..Default::default()
        };
        let mut seen = HashSet::new();
        let mut rows = Vec::new();
        if !json {
            println!("SNAPSHOT\tSANDBOX\tSTATUS\tCREATED");
        }
        loop {
            let page = match &self.id {
                Some(id) => client.list_sandbox_snapshots(id, &query).await?,
                None => client.list_snapshots(&query).await?,
            };
            for snapshot in page.snapshots {
                if json {
                    rows.push(summary(&snapshot));
                } else {
                    print_summary(&snapshot);
                }
            }
            let Some(info) = page.page_info.filter(|p| p.has_more) else {
                break;
            };
            if !self.all {
                if !json {
                    eprintln!("More snapshots available. Use --all to fetch every page.");
                }
                break;
            }
            let cursor = info.next_cursor.context("missing snapshot page cursor")?;
            ensure!(seen.insert(cursor.clone()), "repeated snapshot page cursor");
            query.cursor = Some(cursor);
        }
        if json {
            println!("{}", Value::Array(rows));
        }
        Ok(())
    }
}

#[derive(Args)]
#[command(
    subcommand_negates_reqs = true,
    override_usage = "boatr snapshot [OPTIONS] <ID> <NAME>\n       boatr snapshot [OPTIONS] <COMMAND>"
)]
pub struct Snapshot {
    /// Compare all files with disk before saving.
    #[arg(long)]
    exact: bool,
    /// Sandbox to save.
    #[arg(required = true)]
    id: Option<String>,
    /// Saved snapshot name. Reusing a name replaces it.
    #[arg(required = true)]
    name: Option<String>,
    #[command(subcommand)]
    action: Option<Action>,
}

#[derive(Subcommand)]
enum Action {
    /// Issue a one-time-visible code for deploying this saved snapshot.
    Share { name: String },
    /// Show share IDs, prefixes, usage and revocation status.
    Shares { name: String },
    /// Revoke a share ID without removing existing copies.
    Unshare { name: String, share_id: String },
    /// List reusable named snapshots or inspect one by name.
    Saved { name: Option<String> },
    /// Show a sandbox's most recent filesystem snapshot.
    Latest { id: String },
    /// Inspect the contents of a snapshot or the latest snapshot of a sandbox.
    Tree { id: String },
    /// Restore a snapshot or the latest snapshot of a sandbox into a new directory.
    Pull {
        id: String,
        /// Defaults to the snapshot ID.
        #[arg(short, long, value_name = "DIR")]
        out: Option<PathBuf>,
        /// Download only this file or directory. Repeat for multiple paths.
        #[arg(long = "path", value_name = "PATH")]
        paths: Vec<String>,
    },
    /// Permanently delete filesystem snapshots by ID or by sandbox.
    Delete {
        #[arg(required_unless_present = "all", conflicts_with = "all")]
        ids: Vec<String>,
        /// Delete all ordinary snapshots for this sandbox.
        #[arg(long, value_name = "SANDBOX")]
        all: Option<String>,
        #[arg(long, required = true)]
        yes: bool,
    },
    /// Permanently remove a named snapshot.
    Rm {
        name: String,
        #[arg(long, required = true)]
        yes: bool,
    },
}

async fn resolve(client: &Client, id: String) -> Result<String> {
    if id.starts_with("bx_") {
        let latest = client.latest_sandbox_snapshot(&id).await?;
        Ok(latest.snapshot.context("sandbox has no snapshots")?.id)
    } else {
        Ok(id)
    }
}

fn saved(s: &SavedSnapshot) -> Value {
    json!({"name":s.name,"status":s.status,"error":s.error,"sourceSandboxId":s.source_sandbox_id,
        "snapshotId":s.snapshot_id,"type":s.machine_type,"sizeBytes":s.size_bytes,"createdAt":s.created_at})
}

fn print_saved(s: &SavedSnapshot, json: bool) {
    if json {
        println!("{}", saved(s));
        return;
    }
    println!(
        "{}\t{}\t{}\t{}",
        s.name,
        s.status,
        s.source_sandbox_id,
        s.snapshot_id.as_deref().unwrap_or("-")
    );
    if let Some(error) = &s.error {
        eprintln!("{}: {error}", s.name);
    }
}

impl Snapshot {
    pub fn scope(&self) -> &'static str {
        match self.action {
            None
            | Some(
                Action::Share { .. }
                | Action::Unshare { .. }
                | Action::Rm { .. }
                | Action::Delete { .. },
            ) => "snapshot.write",
            Some(_) => "snapshot.read",
        }
    }

    pub async fn run(self, client: &Client, api: &crate::auth::Api<'_>, json: bool) -> Result<()> {
        ensure!(
            self.action.is_none() || (self.id.is_none() && !self.exact),
            "provide either ID NAME or a snapshot subcommand"
        );
        match self.action {
            Some(Action::Share { name }) => sharing::create(client, &name, json).await?,
            Some(Action::Shares { name }) => sharing::list(client, &name, json).await?,
            Some(Action::Unshare { name, share_id }) => {
                sharing::revoke(api, &name, &share_id, json).await?
            }
            None => {
                let request = SavedSnapshotSaveRequest {
                    sandbox_id: self.id.context("missing sandbox ID")?,
                    name: self.name.context("missing snapshot name")?,
                };
                let mut body = serde_json::to_value(request)?;
                if self.exact {
                    body["exact"] = json!(true);
                }
                let result: boat_sdk::snapshots::models::SavedSnapshotSavingResponse =
                    client.post_json(&["saved-snapshots"], &body).await?;
                print_saved(&result.snapshot, json);
            }
            Some(Action::Saved { name: Some(name) }) => {
                let result = client.get_saved_snapshot(&name).await?;
                print_saved(&result.snapshot, json);
            }
            Some(Action::Saved { name: None }) => {
                let result = client.list_saved_snapshots(&Default::default()).await?;
                if json {
                    println!(
                        "{}",
                        Value::Array(result.snapshots.iter().map(saved).collect())
                    );
                } else {
                    println!("NAME\tSTATUS\tSANDBOX\tSNAPSHOT");
                    for s in result.snapshots {
                        print_saved(&s, false);
                    }
                }
            }
            Some(Action::Latest { id }) => {
                let latest = client.latest_sandbox_snapshot(&id).await?.snapshot;
                if json {
                    println!("{}", json!(latest.as_ref().map(summary)));
                } else if let Some(s) = latest {
                    print_summary(&s);
                } else {
                    println!("No snapshots for {id}");
                }
            }
            Some(Action::Tree { id }) => {
                let tree = client.snapshot_tree(&resolve(client, id).await?).await?;
                if json {
                    let entries: Vec<_> = tree
                        .entries
                        .iter()
                        .map(|e| json!({"path":e.path,"kind":e.kind,"size":e.size}))
                        .collect();
                    println!(
                        "{}",
                        json!({"snapshotId":tree.snapshot_id,"sandboxId":tree.sandbox_id,
                        "generation":tree.generation,"treeAvailable":tree.tree_available,
                        "truncated":tree.truncated,"fileCount":tree.file_count,"totalSizeBytes":tree.total_size_bytes,
                        "reason":tree.reason,"entries":entries})
                    );
                } else {
                    ensure!(
                        tree.tree_available,
                        "{}",
                        tree.reason
                            .as_deref()
                            .unwrap_or("snapshot tree unavailable")
                    );
                    for entry in tree.entries {
                        println!("{}\t{}", entry.kind, entry.path);
                    }
                    if tree.truncated {
                        eprintln!("Boat truncated this snapshot tree.");
                    }
                }
            }
            Some(Action::Pull { id, out, paths }) => {
                let id = resolve(client, id).await?;
                pull::restore(client, &id, out, paths, json).await?;
            }
            Some(Action::Rm { name, .. }) => {
                let result = client.delete_saved_snapshot(&name).await?;
                if json {
                    println!("{}", json!({"name":result.name,"status":result.status}));
                } else {
                    println!("{}\t{}", result.name, result.status);
                }
            }
            Some(Action::Delete { ids, all, .. }) => {
                let mut operations = Vec::new();
                if let Some(id) = all {
                    operations = client.delete_sandbox_snapshots(&id).await?.operations;
                } else {
                    for id in ids {
                        operations.push(
                            client
                                .delete_snapshot(&id)
                                .await
                                .with_context(|| format!("delete snapshot {id}"))?
                                .operation,
                        );
                    }
                }
                if json {
                    let rows: Vec<_> = operations
                        .iter()
                        .map(|op| json!({"id":op.target_id,"operationId":op.id,"status":op.status}))
                        .collect();
                    println!("{}", Value::Array(rows));
                } else {
                    for op in operations {
                        println!("{}\t{}\tdeletion: {}", op.target_id, op.status, op.id);
                    }
                }
            }
        }
        Ok(())
    }
}
