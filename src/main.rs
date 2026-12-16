mod access;
mod agents;
mod ai;
mod api_keys;
mod apps;
mod auth;
mod billing;
mod ci;
mod compliance;
mod context;
mod environments;
mod files;
mod integrations;
mod keys;
mod lifecycle;
mod network;
mod org;
mod processes;
mod provision;
mod push;
mod run;
mod snapshots;
mod ssh;

use std::{io, process::ExitCode};

use anyhow::Result;
use boat_sdk::{
    Client,
    sandbox::{
        AutoStop, MachineSize, UsageWindow,
        requests::{ForkRequest, ResumeRequest, UpdateSandboxRequest},
        resources::Sandbox,
    },
};
use clap::{Args, CommandFactory, Parser, Subcommand};
use clap_complete::{Shell, generate};
use serde_json::{Value, json};

#[derive(Parser)]
#[command(
    name = "boatr",
    version,
    about = "Manage Boat sandboxes. Sign in with boatr login or set BOAT_API_KEY."
)]
struct Cli {
    /// Local age identity. Must match the pinned account key.
    #[arg(long, global = true, env = "BOAT_KEY_FILE")]
    key_file: Option<std::path::PathBuf>,
    /// Boat API root, including /api/v1.
    #[arg(long, global = true, env = "BOAT_API_URL")]
    api_url: Option<String>,
    /// Organization ID or name.
    #[arg(long, global = true, env = "BOAT_ORG")]
    org: Option<String>,
    /// Print machine-readable API results.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Sign in to Boat with your browser.
    Login {
        /// Print the sign-in link without opening a browser.
        #[arg(long)]
        no_browser: bool,
    },
    /// Revoke and remove the saved Boat OAuth session.
    Logout,
    /// Show the active authentication method and granted OAuth scopes.
    Status {
        /// Exit unsuccessfully if no local credential is configured.
        #[arg(long)]
        check: bool,
    },
    /// Create scoped API keys and manage their lifecycle.
    #[command(subcommand)]
    ApiKey(api_keys::Action),
    /// Manage customer-held keys and sealed restore delivery.
    #[command(subcommand)]
    Key(keys::Key),
    /// Register and manage sandbox lifecycle webhooks.
    #[command(subcommand)]
    Webhook(integrations::Webhook),
    /// Manage OAuth applications and connected products.
    #[command(subcommand)]
    App(apps::App),
    /// Inspect GitHub Actions jobs and configure Boat runners.
    Ci(ci::Ci),
    /// Inspect and send data processing agreements.
    Dpa {
        #[command(subcommand)]
        action: Option<compliance::Dpa>,
    },
    /// Inspect subprocessor lists and manage change notifications.
    Subprocessors {
        #[command(subcommand)]
        action: Option<compliance::Processors>,
    },
    /// Inspect or enable delete-on-stop retention.
    #[command(subcommand)]
    DataRetention(compliance::Retention),
    /// Inspect asynchronous data deletion.
    #[command(subcommand)]
    Deletion(compliance::Deletion),
    /// Show or configure OpenTelemetry export.
    Telemetry {
        #[command(subcommand)]
        action: Option<integrations::Telemetry>,
    },
    /// Manage AI credentials, provider accounts, usage and the proxy.
    #[command(subcommand)]
    Ai(ai::Action),
    /// Show plan details or manage a subscription.
    Billing {
        #[arg(long)]
        all: bool,
        #[command(subcommand)]
        action: Option<billing::Plan>,
    },
    /// Inspect the wallet or manage top-ups.
    Wallet {
        #[command(subcommand)]
        action: Option<billing::Wallet>,
    },
    /// Set the default sandbox, show it with no ID, or forget it with --clear.
    #[command(visible_alias = "current")]
    Use {
        #[arg(conflicts_with = "clear")]
        id: Option<String>,
        #[arg(long)]
        clear: bool,
    },
    /// Manage versioned sandbox environments.
    #[command(subcommand)]
    Env(environments::Env),
    /// Inspect or change a sandbox network policy.
    #[command(subcommand)]
    Network(network::Network),
    /// Manage the active wallet, organization membership and visibility defaults.
    Org {
        #[command(subcommand)]
        action: Option<org::Org>,
    },
    /// List running sandboxes, or use --all for every state.
    List(lifecycle::List),
    /// Change the display name of a sandbox.
    Rename {
        id: String,
        #[arg(value_parser = clap::builder::NonEmptyStringValueParser::new())]
        name: String,
    },
    /// Set the remaining time before a sandbox stops automatically.
    Extend {
        id: String,
        #[command(flatten)]
        lifetime: lifecycle::Lifetime,
    },
    /// Show billable machine time and list-price cost.
    Usage {
        id: String,
        /// Start of the window (ISO 8601 or Unix seconds).
        #[arg(long)]
        since: Option<String>,
        /// End of the window (ISO 8601 or Unix seconds).
        #[arg(long)]
        until: Option<String>,
    },
    /// Show sandbox capacity and whether another sandbox can start.
    Limits {
        /// Include start quotas, plan balances and machine availability.
        #[arg(long, visible_alias = "details")]
        all: bool,
    },
    /// Show sandbox details.
    Info { id: String },
    /// Start provisioning a sandbox.
    New(Box<provision::New>),
    /// Recover an unreachable sandbox, potentially from its last snapshot.
    Recover { id: String },
    /// Share with the organization. Boat permanently removes personal logins.
    Share { id: String },
    /// Make an organization sandbox private again.
    Unshare { id: String },
    /// Request a stop and snapshot.
    Stop {
        id: String,
        /// Freeze processes and compare every file before stopping.
        #[arg(long)]
        exact: bool,
        #[arg(short, long)]
        yes: bool,
        /// Read an earlier stop instead of stopping.
        #[arg(long,conflicts_with_all=["force","exact"])]
        status: Option<String>,
        /// Stop even if the snapshot fails.
        #[arg(long)]
        force: bool,
    },
    /// Restore a stopped sandbox.
    Resume {
        id: String,
        #[arg(long, requires = "no_env")]
        keep_files: bool,
        #[arg(long)]
        beta_resume_memory_snapshot: bool,
        #[arg(long, conflicts_with = "wait")]
        no_wait: bool,
        #[arg(long)]
        wait: bool,
        #[command(flatten)]
        options: Provision,
    },
    /// Create a sandbox from another sandbox's snapshot.
    Fork {
        id: String,
        #[arg(long, requires = "no_env")]
        keep_files: bool,
        #[arg(long)]
        no_snapshots: bool,
        #[command(flatten)]
        network: Box<network::Policy>,
        #[arg(long)]
        wait: bool,
        #[arg(long)]
        no_monitoring: bool,
        #[command(flatten)]
        labels: lifecycle::Labels,
        #[command(flatten)]
        options: Provision,
    },
    /// Permanently delete a sandbox and its snapshots.
    Delete {
        #[arg(required_unless_present = "label")]
        id: Option<String>,
        /// Delete every sandbox with this exact label.
        #[arg(long,conflicts_with="id",value_parser=lifecycle::parse_label)]
        label: Option<String>,
        #[arg(long, required = true)]
        yes: bool,
    },
    /// Run a command via the Boat API or manage a detached command.
    Exec(processes::Exec),
    /// Create a sandbox, run one command and delete the sandbox unless --keep is set.
    Run(run::Run),
    /// Show live processes or the last stored sample of a stopped sandbox.
    Ps { id: String },
    /// List command history or read a command's stored output.
    History(processes::History),
    /// Send a task to a coding agent and follow its reply.
    Prompt(agents::Prompt),
    /// Check a submitted prompt without starting another turn.
    PromptStatus { id: String, prompt_id: String },
    /// List agent conversations, most recently active first.
    #[command(visible_alias = "convos")]
    Conversations { id: String },
    /// Read agent history or follow new events.
    Events(agents::Events),
    /// Send a follow-up instruction to a running agent.
    Steer {
        #[command(flatten)]
        target: agents::Target,
        #[arg(required = true)]
        message: Vec<String>,
    },
    /// Stop one conversation, or all running conversations if --convo is omitted.
    Interrupt(agents::Target),
    /// Publish a sandbox port on a private HTTPS URL by default.
    Host(access::Host),
    /// Open the sandbox desktop or print its session URL.
    Desktop(access::Desktop),
    /// Get a Chrome-only session URL for a running sandbox.
    Browser(access::Browser),
    /// Open a shell or run a command with OpenSSH.
    Ssh {
        id: String,
        #[arg(short = 't', long)]
        tty: bool,
        #[command(flatten)]
        connection: ssh::Connection,
        #[arg(trailing_var_arg = true)]
        command: Vec<String>,
    },
    /// Copy a file to or from ID:PATH.
    Scp {
        source: String,
        destination: String,
        #[arg(short, long)]
        recursive: bool,
        #[command(flatten)]
        connection: ssh::Connection,
    },
    /// Forward a port through SSH.
    Forward {
        id: String,
        #[command(flatten)]
        ports: ssh::Ports,
        #[command(flatten)]
        connection: ssh::Connection,
    },
    /// Copy a directory over SSH, respecting Git ignore rules.
    Push {
        id: String,
        dir: std::path::PathBuf,
        /// Destination directory (defaults to the local folder name under /home/user).
        #[arg(long)]
        to: Option<String>,
        #[command(flatten)]
        connection: ssh::Connection,
    },
    /// Manage files through the Boat API without SSH.
    #[command(subcommand)]
    Files(files::Files),
    /// List filesystem snapshots across all sandboxes or for one sandbox.
    Snapshots(snapshots::List),
    /// Save a named snapshot or manage existing snapshots.
    Snapshot(snapshots::Snapshot),
    /// Generate a shell completion script.
    Completions { shell: Shell },
}

#[derive(Args)]
struct Provision {
    /// Only provision if a machine is immediately available.
    #[arg(long)]
    fail_fast: bool,
    /// Override an environment variable. Repeat for several.
    #[arg(short = 'e', long, value_name = "KEY=VALUE")]
    env: Vec<String>,
    #[arg(long = "type", value_parser = parse_size)]
    size: Option<MachineSize>,
    /// Auto-stop after this many seconds.
    #[arg(long, conflicts_with = "no_auto_stop", value_parser = clap::value_parser!(u32).range(1..))]
    ttl: Option<u32>,
    #[arg(long)]
    no_auto_stop: bool,
    #[arg(long, conflicts_with = "environment")]
    no_env: bool,
    #[arg(long)]
    environment: Option<String>,
}

fn parse_size(value: &str) -> Result<MachineSize, String> {
    match value {
        "small" => Ok(MachineSize::Small),
        "default" => Ok(MachineSize::Default),
        "large" => Ok(MachineSize::Large),
        "xlarge" => Ok(MachineSize::Xlarge),
        _ => Err("expected small, default, large or xlarge".into()),
    }
}

impl Provision {
    fn auto_stop(&self) -> Option<AutoStop> {
        self.ttl
            .map(AutoStop::AfterSeconds)
            .or(self.no_auto_stop.then_some(AutoStop::Disabled))
    }
}

// A single string is shell source. Multiple arguments retain their local boundaries.
fn shell_command(args: Vec<String>) -> String {
    if args.len() == 1 {
        args.into_iter().next().unwrap()
    } else {
        shell_words::join(args)
    }
}

fn summary(s: &Sandbox) -> Value {
    json!({"id":s.id,"name":s.name,"state":s.state,"type":s.machine_type,
        "ip":s.ip,"sshEndpoint":s.ssh_endpoint,"createdAt":s.created_at,
        "archiveAfter":s.archive_after,"ttlSeconds":s.ttl_seconds,"labels":s.labels,
        "stoppedAt":s.stopped_at,"dataExpiredAt":s.data_expired_at,"error":s.error})
}

fn show(s: &Sandbox, json: bool) {
    if json {
        println!("{}", summary(s));
    } else {
        println!("{}  {}  {}", s.id, s.state, s.name);
        if let Some(labels) = &s.labels {
            for (key, value) in labels {
                println!("Label: {key}={value}");
            }
        }
        for (label, value) in [
            ("Type", &s.machine_type),
            ("IP", &s.ip),
            ("SSH", &s.ssh_endpoint),
            ("Created", &s.created_at),
            ("Auto-stop", &s.archive_after),
            ("Error", &s.error),
        ] {
            if let Some(value) = value {
                println!("{label}: {value}");
            }
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<ExitCode> {
    let cli = context::parse();
    match cli.command {
        Command::DataRetention(compliance::Retention::Enable { .. }) => {
            auth::enable_retention(cli.api_url.as_deref(), cli.org.as_deref(), cli.json).await?;
            return Ok(ExitCode::SUCCESS);
        }
        Command::Use { id, clear } => {
            context::select(id, clear, cli.json)?;
            return Ok(ExitCode::SUCCESS);
        }
        Command::Completions { shell } => {
            generate(shell, &mut Cli::command(), "boatr", &mut io::stdout());
            return Ok(ExitCode::SUCCESS);
        }
        Command::Login { no_browser } => {
            auth::login(no_browser, cli.json).await?;
            return Ok(ExitCode::SUCCESS);
        }
        Command::Logout => {
            auth::logout(cli.json).await?;
            return Ok(ExitCode::SUCCESS);
        }
        Command::Status { check } => {
            let signed_in = auth::status(cli.json)?;
            if check && !signed_in {
                return Ok(ExitCode::FAILURE);
            }
            return Ok(ExitCode::SUCCESS);
        }
        _ => {}
    }
    let (mut config, api) =
        auth::config(&cli.command, cli.api_url.as_deref(), cli.org.as_deref()).await?;
    if let Some(org) = &cli.org {
        config = config.with_organization(org)?;
    }
    let Some((client, sealed)) = keys::prepare(&cli, Client::from_config(config)?, &api).await?
    else {
        return Ok(ExitCode::SUCCESS);
    };
    let status = |id: &str, state: &str| {
        if cli.json {
            println!("{}", json!({"id":id,"status":state}));
        } else {
            println!("{id}  {state}");
        }
    };
    match cli.command {
        Command::List(list) => list.run(&client, cli.json).await?,
        Command::Dpa { action } => {
            compliance::dpa(&api, &client, cli.org.as_deref(), action, cli.json).await?
        }
        Command::Subprocessors { action } => {
            compliance::processors(&api, &client, cli.org.as_deref(), action, cli.json).await?
        }
        Command::DataRetention(_) => compliance::show(
            auth::send(
                api.request(reqwest::Method::GET, &["account", "data-retention"])?,
                None,
            )
            .await?,
            cli.json,
        ),
        Command::Deletion(compliance::Deletion::Status { id }) => compliance::show(
            auth::send(
                api.request(reqwest::Method::GET, &["deletion-operations", &id])?,
                None,
            )
            .await?,
            cli.json,
        ),
        Command::Rename { id, name } => {
            let request = UpdateSandboxRequest {
                name: Some(name),
                ..Default::default()
            };
            show(
                &client.update_sandbox(&id, &request).await?.sandbox,
                cli.json,
            );
        }
        Command::Extend { id, lifetime } => {
            let request = UpdateSandboxRequest {
                ttl_seconds: Some(lifetime.auto_stop()),
                ..Default::default()
            };
            let sandbox = client.update_sandbox(&id, &request).await?.sandbox;
            show(&sandbox, cli.json);
            if !cli.json && sandbox.archive_after.is_none() && sandbox.ttl_seconds.is_none() {
                println!("Auto-stop: disabled");
            }
        }
        Command::Usage { id, since, until } => {
            lifecycle::usage(&client, &id, UsageWindow { since, until }, cli.json).await?
        }
        Command::Limits { all } => lifecycle::limits(&client, all, cli.json).await?,
        Command::Info { id } => show(&client.get_sandbox(&id).await?.sandbox, cli.json),
        Command::New(new) => new.run(&client, sealed, cli.json).await?,
        Command::Network(action) => action.run(&client, &api, cli.json).await?,
        Command::Webhook(action) => action.run(&api, cli.json).await?,
        Command::App(action) => action.run(&api, cli.json).await?,
        Command::Key(_) => unreachable!(),
        Command::Ci(ci) => ci.run(&client, &api, cli.org.as_deref(), cli.json).await?,
        Command::Telemetry { action } => integrations::telemetry(action, &api, cli.json).await?,
        Command::Billing { action, all } => {
            billing::run(
                &client,
                &api,
                cli.org.as_deref(),
                action.unwrap_or(billing::Plan::Status),
                all,
                cli.json,
            )
            .await?
        }
        Command::Wallet { action } => {
            billing::run(
                &client,
                &api,
                cli.org.as_deref(),
                billing::Plan::Wallet(action.unwrap_or(billing::Wallet::Status)),
                false,
                cli.json,
            )
            .await?
        }
        Command::ApiKey(action) => action.run(&client, cli.json).await?,
        Command::Ai(action) => {
            action
                .run(&client, &api, cli.org.as_deref(), cli.json)
                .await?
        }
        Command::Org { action } => {
            action
                .unwrap_or(org::Org::Status)
                .run(&client, &api, cli.org.as_deref(), cli.json)
                .await?
        }
        Command::Share { id } => snapshots::visibility(&client, &id, true, cli.json).await?,
        Command::Unshare { id } => snapshots::visibility(&client, &id, false, cli.json).await?,
        Command::Recover { id } => {
            let response: Value = client
                .post_json(&["sandboxes", &id, "recover"], &json!({}))
                .await?;
            if cli.json {
                println!("{response}");
            } else {
                println!(
                    "{id}  {}",
                    response["message"].as_str().unwrap_or("recovering")
                );
            }
        }
        Command::Stop {
            id,
            force,
            exact,
            status: stop,
            ..
        } => {
            let result: serde_json::Value = if let Some(stop) = stop {
                client
                    .get_json(&["sandboxes", &id, "stops", &stop], &())
                    .await?
            } else {
                let mut body = json!({});
                if force {
                    body["force"] = json!(true);
                }
                if exact {
                    body["exact"] = json!(true);
                }
                client.post_json(&["sandboxes", &id, "stop"], &body).await?
            };
            if cli.json {
                println!("{result}");
            } else {
                println!("{result:#}");
            }
        }
        Command::Resume {
            id,
            options,
            wait,
            keep_files,
            beta_resume_memory_snapshot,
            ..
        } => {
            let request = ResumeRequest {
                ttl_seconds: options.auto_stop(),
                env: options.variables()?,
                fail_fast: options.fail_fast.then_some(true),
                machine_type: options.size,
                environment: options.environment,
                no_env: options.no_env.then_some(true),
            };
            let result = if !keep_files && !beta_resume_memory_snapshot {
                keys::provisioned(client.resume_sandbox(&id, &request).await)?
            } else {
                anyhow::ensure!(
                    !sealed,
                    "sealed resume does not support --keep-files or --beta-resume-memory-snapshot"
                );
                let mut body = serde_json::to_value(request)?;
                if keep_files {
                    body["keepFiles"] = json!(true);
                }
                if beta_resume_memory_snapshot {
                    body["memorySnapshot"] = json!(true);
                }
                client
                    .post_json(&["sandboxes", &id, "resume"], &body)
                    .await?
            };
            if wait {
                show(&run::ready(&client, &result.id, None).await?, cli.json);
            } else {
                status(&result.id, &result.status);
            }
        }
        Command::Fork {
            id,
            keep_files,
            no_snapshots,
            network,
            options,
            labels,
            wait,
            no_monitoring,
        } => {
            let request = ForkRequest {
                labels: labels.into_map()?,
                ttl_seconds: options.auto_stop(),
                env: options.variables()?,
                fail_fast: options.fail_fast.then_some(true),
                monitoring: no_monitoring.then_some(false),
                machine_type: options.size,
                environment: options.environment,
                no_env: options.no_env.then_some(true),
            };
            let mut body = network.apply(&request)?;
            if keep_files {
                body["keepFiles"] = json!(true);
            }
            if no_snapshots {
                body["snapshots"] = json!(false);
            }
            let result = if !keep_files && !no_snapshots && body.get("network").is_none() {
                keys::provisioned(client.fork_sandbox(&id, &request, None).await)?
            } else {
                anyhow::ensure!(
                    !sealed,
                    "sealed fork does not support network overrides, --keep-files or --no-snapshots"
                );
                client.post_json(&["sandboxes", &id, "fork"], &body).await?
            };
            if wait {
                show(&run::ready(&client, &result.id, None).await?, cli.json);
            } else {
                status(&result.id, &result.status);
            }
        }
        Command::Delete { id, label, .. } => {
            let ids = match label {
                Some(label) => lifecycle::matching(&client, label).await?,
                None => id.into_iter().collect(),
            };
            for id in ids {
                let op = client.delete_sandbox(&id).await?.operation;
                if cli.json {
                    println!(
                        "{}",
                        json!({"id":id,"operationId":op.id,"status":op.status})
                    );
                } else {
                    println!("{id}  {}  deletion: {}", op.status, op.id);
                }
            }
        }
        Command::Exec(exec) => return exec.run(&client, cli.json).await,
        Command::Run(job) => {
            anyhow::ensure!(
                !sealed,
                "run requires command streaming, which is unavailable on sealed sandboxes"
            );
            return job.run(&client, cli.json).await;
        }
        Command::Ps { id } => processes::ps(&client, &id, cli.json).await?,
        Command::History(history) => history.run(&client, cli.json).await?,
        Command::Prompt(prompt) => prompt.run(&client, sealed, cli.json).await?,
        Command::PromptStatus { id, prompt_id } => {
            agents::status(&client, &id, &prompt_id, cli.json).await?
        }
        Command::Conversations { id } => agents::conversations(&client, &id, cli.json).await?,
        Command::Events(events) => events.run(&client, cli.json).await?,
        Command::Steer { target, message } => {
            target.steer(&client, message, sealed, cli.json).await?
        }
        Command::Interrupt(target) => target.interrupt(&client, sealed, cli.json).await?,
        Command::Host(host) => host.run(&client, cli.json).await?,
        Command::Desktop(desktop) => desktop.run(&client, cli.json).await?,
        Command::Browser(browser) => browser.run(&client, cli.json).await?,
        Command::Ssh {
            id,
            tty,
            connection,
            command,
        } => {
            let mut ssh = connection.prepare(&client, &id, "ssh").await?;
            if tty {
                ssh.arg("-tt");
            }
            ssh.arg("boatr");
            if !command.is_empty() {
                ssh.arg(shell_command(command));
            }
            return ssh::replace(ssh);
        }
        Command::Scp {
            source,
            destination,
            recursive,
            connection,
        } => {
            return connection
                .copy(&client, source, destination, recursive)
                .await;
        }
        Command::Forward {
            id,
            ports,
            connection,
        } => {
            let mut ssh = connection.prepare(&client, &id, "ssh").await?;
            ports.apply(&mut ssh);
            return ssh::replace(ssh);
        }
        Command::Push {
            id,
            dir,
            to,
            connection,
        } => {
            push::run(&client, &id, dir, to, connection, cli.json).await?;
        }
        Command::Env(command) => {
            command
                .run(&client, &api, cli.org.as_deref(), cli.json)
                .await?
        }
        Command::Files(command) => command.run(&client, cli.json).await?,
        Command::Snapshots(list) => list.run(&client, cli.json).await?,
        Command::Snapshot(snapshot) => snapshot.run(&client, &api, cli.json).await?,
        Command::Use { .. }
        | Command::Login { .. }
        | Command::Logout
        | Command::Status { .. }
        | Command::Completions { .. } => {
            unreachable!()
        }
    }
    Ok(ExitCode::SUCCESS)
}
