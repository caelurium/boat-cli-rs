use crate::{Provision, processes::Exec, push, ssh::Connection};
use anyhow::{Context, Result, bail, ensure};
use boat_sdk::{
    Client,
    sandbox::{requests::CreateSandboxRequest, resources::Sandbox},
};
use clap::Args;
use serde_json::json;
use std::{path::PathBuf, process::ExitCode, time::Duration};
use tokio::time::{sleep, timeout};

#[derive(Args)]
pub struct Run {
    #[arg(long, conflicts_with = "org")]
    personal: bool,
    #[command(flatten)]
    options: Provision,
    /// Start from a named snapshot or share code.
    #[arg(long)]
    from: Option<String>,
    /// Upload a local directory using SSH before running.
    #[arg(long)]
    push: Option<PathBuf>,
    #[command(flatten)]
    connection: Connection,
    /// Working directory under /home/user (defaults to the uploaded directory).
    #[arg(long)]
    cwd: Option<String>,
    /// Command timeout in seconds (zero means unlimited).
    #[arg(long, default_value_t = 0)]
    timeout: u32,
    /// Retain the sandbox and enable snapshots.
    #[arg(long)]
    keep: bool,
    #[arg(required = true, trailing_var_arg = true)]
    command: Vec<String>,
}

pub async fn ready(client: &Client, id: &str, initial: Option<Sandbox>) -> Result<Sandbox> {
    timeout(Duration::from_secs(600), async {
        let mut sandbox = match initial {
            Some(s) => s,
            None => client.get_sandbox(id).await?.sandbox,
        };
        loop {
            match sandbox.state.as_str() {
                "ready" | "idle" | "running" => return Ok(sandbox),
                "error" | "cancelled" | "archived" | "archiving" => {
                    bail!("sandbox {id}: {}", sandbox.state)
                }
                _ => sleep(Duration::from_secs(2)).await,
            }
            sandbox = client.get_sandbox(id).await?.sandbox;
        }
    })
    .await
    .with_context(|| format!("timed out waiting for sandbox {id}"))?
}

impl Run {
    pub fn check_scopes(&self, scopes: &[String]) -> Result<()> {
        let has = |name: &str| scopes.iter().any(|s| s == name);
        ensure!(
            has("sandbox.read") && has("exec"),
            "grant sandbox.read and exec with boatr login"
        );
        ensure!(
            self.push.is_none() || has("ssh"),
            "grant ssh for --push with boatr login"
        );
        ensure!(
            self.keep || has("sandbox.delete") || has("sandbox.delete-own"),
            "grant sandbox.delete for cleanup or use --keep"
        );
        Ok(())
    }

    pub async fn run(self, client: &Client, json: bool) -> Result<ExitCode> {
        let request = CreateSandboxRequest {
            org: self.personal.then(|| "personal".into()),
            from: self.from,
            ttl_seconds: self.options.auto_stop(),
            env: self.options.variables()?,
            fail_fast: self.options.fail_fast.then_some(true),
            machine_type: self.options.size,
            no_env: self.options.no_env.then_some(true),
            environment: self.options.environment,
            snapshots: (!self.keep).then_some(false),
            ..Default::default()
        };
        let sandbox = client.create_sandbox(&request, None).await?.sandbox;
        let id = sandbox.id.clone();
        eprintln!("Sandbox: {id}");
        let job = async {
            ready(client, &id, Some(sandbox)).await?;
            let mut cwd = self.cwd;
            if let Some(dir) = self.push {
                let (dest, _) = push::upload(client, &id, dir, None, self.connection).await?;
                cwd.get_or_insert_with(|| dest.trim_start_matches("/home/user/").to_owned());
            }
            Exec::job(id.clone(), self.command, cwd, self.timeout)
                .run(client, json)
                .await
        };
        let result = tokio::select! {
            result=job=>result,
            signal=tokio::signal::ctrl_c()=>signal.map(|_|ExitCode::from(130)).map_err(Into::into),
        };
        if !self.keep {
            client
                .delete_sandbox(&id)
                .await
                .with_context(|| format!("cleanup failed; retry with boatr delete {id} --yes"))?;
        }
        // Usage remains available after deletion. Never delay cleanup for billing.
        if let Ok(Ok(u)) = timeout(
            Duration::from_secs(5),
            client.sandbox_usage(&id, &Default::default()),
        )
        .await
        {
            if json {
                println!(
                    "{}",
                    json!({"type":"usage","sandboxId":id,"seconds":u.seconds,"dollars":u.dollars,"kept":self.keep})
                );
            } else {
                eprintln!(
                    "{} billable seconds  ${:.4} at list price",
                    u.seconds, u.dollars
                );
            }
        }
        result
    }
}
