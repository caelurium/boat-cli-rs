use crate::{Provision, lifecycle::Labels, run, show, summary};
use anyhow::{Context, Result, ensure};
use boat_sdk::{
    Client,
    sandbox::requests::{CreateSandboxRequest, HostPortRequest, InitialFile},
};
use clap::Args;
use serde_json::json;
use std::{collections::BTreeMap, fs, path::PathBuf};

impl Provision {
    pub fn variables(&self) -> Result<Option<BTreeMap<String, String>>> {
        let mut vars = BTreeMap::new();
        for pair in &self.env {
            let (key, value) = pair.split_once('=').context("expected --env KEY=VALUE")?;
            ensure!(!key.is_empty(), "empty variable name");
            vars.insert(key.to_owned(), value.to_owned());
        }
        Ok((!vars.is_empty()).then_some(vars))
    }
}

#[derive(Args)]
pub struct New {
    #[arg(long,requires_all=["no_env","from"])]
    keep_files: bool,
    #[arg(long)]
    name: Option<String>,
    #[arg(long)]
    from: Option<String>,
    #[command(flatten)]
    labels: Labels,
    #[command(flatten)]
    options: Provision,
    #[command(flatten)]
    network: crate::network::Policy,
    #[arg(long)]
    no_monitoring: bool,
    #[arg(long)]
    no_snapshots: bool,
    #[arg(long, conflicts_with = "org")]
    personal: bool,
    #[arg(long,value_parser=["private","shared"])]
    visibility: Option<String>,
    /// Return every created sandbox without waiting.
    #[arg(long,value_parser=clap::value_parser!(i64).range(1..=1000),conflicts_with_all=["wait","host"])]
    count: Option<i64>,
    /// Wait up to ten minutes for the machine to be ready.
    #[arg(long)]
    wait: bool,
    /// Background shell script to start after provisioning.
    #[arg(long)]
    setup_file: Option<PathBuf>,
    /// Seed a text file before setup. Repeat for multiple files.
    #[arg(long, value_name = "SANDBOX_PATH=LOCAL_FILE")]
    file: Vec<String>,
    /// Publish a private or public port during creation.
    #[arg(long, value_name = "PORT[:public]")]
    host: Vec<String>,
}

fn initial_files(files: Vec<String>) -> Result<Option<Vec<InitialFile>>> {
    let mut size = 0;
    let mut output = Vec::new();
    for pair in files {
        let (path, local) = pair
            .split_once('=')
            .context("expected SANDBOX_PATH=LOCAL_FILE")?;
        let content = fs::read_to_string(local).with_context(|| format!("read {local}"))?;
        size += content.len();
        ensure!(size <= 256 * 1024, "initial files exceed 256 KiB");
        output.push(InitialFile {
            path: path.into(),
            content,
            encoding: None,
        });
    }
    Ok((!output.is_empty()).then_some(output))
}

fn ports(values: Vec<String>) -> Result<Option<Vec<HostPortRequest>>> {
    let mut ports = Vec::new();
    for value in values {
        let port = value.strip_suffix(":public").unwrap_or(&value);
        ports.push(HostPortRequest {
            port: port
                .parse::<std::num::NonZeroU16>()
                .context("expected PORT[:public]")?
                .get()
                .into(),
            public: Some(port != value),
            localhost: None,
            title: None,
        });
    }
    Ok((!ports.is_empty()).then_some(ports))
}

impl New {
    pub async fn run(self, client: &Client, sealed: bool, json: bool) -> Result<()> {
        let setup_script = self.setup_file.map(fs::read_to_string).transpose()?;
        ensure!(
            setup_script.as_ref().is_none_or(|s| s.len() <= 65536),
            "setup script exceeds 64 KiB"
        );
        let request = CreateSandboxRequest {
            name: self.name,
            from: self.from,
            labels: self.labels.into_map()?,
            ttl_seconds: self.options.auto_stop(),
            env: self.options.variables()?,
            fail_fast: self.options.fail_fast.then_some(true),
            machine_type: self.options.size,
            environment: self.options.environment,
            no_env: self.options.no_env.then_some(true),
            monitoring: self.no_monitoring.then_some(false),
            snapshots: self.no_snapshots.then_some(false),
            org: self.personal.then(|| "personal".into()),
            visibility: self.visibility,
            count: self.count,
            setup_script,
            files: initial_files(self.file)?,
            hosted_ports: ports(self.host)?,
            ..Default::default()
        };
        let mut body = self.network.apply(&request)?;
        if self.keep_files {
            body["keepFiles"] = json!(true);
        }
        let result = if !self.keep_files && body.get("network").is_none() {
            crate::keys::provisioned(client.create_sandbox(&request, None).await)?
        } else {
            ensure!(
                !sealed,
                "sealed creation does not support network overrides or --keep-files"
            );
            client.post_json(&["sandboxes"], &body).await?
        };
        if let Some(rows) = result.sandboxes {
            if json {
                println!("{}", json!(rows.iter().map(summary).collect::<Vec<_>>()));
            } else {
                for row in rows {
                    println!("{}  {}", row.id, row.state);
                }
            }
            return Ok(());
        }
        let mut sandbox = result.sandbox;
        if self.wait {
            let id = sandbox.id.clone();
            eprintln!("Sandbox: {id}");
            sandbox = run::ready(client, &id, Some(sandbox)).await?;
        }
        let ports = result.hosted_ports.unwrap_or_default();
        if json && !ports.is_empty() {
            let mut row = summary(&sandbox);
            row["hostedPorts"]=json!(ports.iter().map(|p|json!({"port":p.port,"url":p.url,"error":p.error,"isProtected":p.is_protected})).collect::<Vec<_>>());
            println!("{row}");
        } else {
            show(&sandbox, json);
            for p in ports {
                println!(
                    "{}: {}",
                    p.port,
                    p.url.or(p.message).or(p.error).unwrap_or_default()
                );
            }
        }
        Ok(())
    }
}
