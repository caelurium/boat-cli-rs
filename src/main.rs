mod auth;
mod environments;
mod files;
mod push;
mod snapshots;
mod ssh;

use std::{io, process::ExitCode};

use anyhow::{Context, Result, ensure};
use boat_sdk::{
    Client,
    commands::CommandRequest,
    sandbox::{
        AutoStop, MachineSize, SandboxListQuery,
        requests::{CreateSandboxRequest, ForkRequest, ResumeRequest, StopRequest},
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
    Status,
    /// Manage versioned sandbox environments.
    #[command(subcommand)]
    Env(environments::Env),
    /// List sandboxes across all result pages.
    List {
        #[arg(long)]
        state: Option<String>,
        #[arg(long)]
        name: Option<String>,
    },
    /// Show sandbox details.
    Info { id: String },
    /// Start provisioning a sandbox.
    New {
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        from: Option<String>,
        #[command(flatten)]
        options: Provision,
    },
    /// Request a stop and snapshot.
    Stop {
        id: String,
        /// Stop even if the snapshot fails.
        #[arg(long)]
        force: bool,
    },
    /// Restore a stopped sandbox.
    Resume {
        id: String,
        #[command(flatten)]
        options: Provision,
    },
    /// Create a sandbox from another sandbox's snapshot.
    Fork {
        id: String,
        #[command(flatten)]
        options: Provision,
    },
    /// Permanently delete a sandbox and its snapshots.
    Delete {
        id: String,
        #[arg(long, required = true)]
        yes: bool,
    },
    /// Run a command via the Boat API.
    Exec {
        id: String,
        #[arg(long)]
        cwd: Option<String>,
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..=600))]
        timeout: Option<u32>,
        #[arg(long)]
        detach: bool,
        #[arg(required = true, trailing_var_arg = true)]
        command: Vec<String>,
    },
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
        "archiveAfter":s.archive_after,"error":s.error})
}

fn show(s: &Sandbox, json: bool) {
    if json {
        println!("{}", summary(s));
    } else {
        println!("{}  {}  {}", s.id, s.state, s.name);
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
    let cli = Cli::parse();
    match cli.command {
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
        Command::Status => {
            auth::status(cli.json)?;
            return Ok(ExitCode::SUCCESS);
        }
        _ => {}
    }
    let mut config = auth::config(&cli.command, cli.api_url.as_deref()).await?;
    if let Some(org) = &cli.org {
        config = config.with_organization(org)?;
    }
    let client = Client::from_config(config)?;
    let status = |id: &str, state: &str| {
        if cli.json {
            println!("{}", json!({"id":id,"status":state}));
        } else {
            println!("{id}  {state}");
        }
    };
    match cli.command {
        Command::List { state, name } => {
            let mut query = SandboxListQuery {
                state,
                name,
                ..Default::default()
            };
            let mut rows = Vec::new();
            loop {
                let page = client.list_sandboxes(&query).await?;
                rows.extend(page.sandboxes);
                let Some(info) = page.page_info.filter(|p| p.has_more) else {
                    break;
                };
                let cursor = info.next_cursor.context("missing next page cursor")?;
                ensure!(
                    query.cursor.as_ref() != Some(&cursor),
                    "repeated page cursor"
                );
                query.cursor = Some(cursor);
            }
            if cli.json {
                println!("{}", Value::Array(rows.iter().map(summary).collect()));
            } else {
                println!("ID\tSTATE\tNAME");
                for s in rows {
                    println!("{}\t{}\t{}", s.id, s.state, s.name);
                }
            }
        }
        Command::Info { id } => show(&client.get_sandbox(&id).await?.sandbox, cli.json),
        Command::New {
            name,
            from,
            options,
        } => {
            let request = CreateSandboxRequest {
                name,
                from,
                ttl_seconds: options.auto_stop(),
                machine_type: options.size,
                environment: options.environment,
                no_env: options.no_env.then_some(true),
                ..Default::default()
            };
            show(
                &client.create_sandbox(&request, None).await?.sandbox,
                cli.json,
            );
        }
        Command::Stop { id, force } => {
            let result = client
                .stop_sandbox(
                    &id,
                    &StopRequest {
                        force: force.then_some(true),
                    },
                )
                .await?;
            status(&result.id, &result.status);
        }
        Command::Resume { id, options } => {
            let request = ResumeRequest {
                ttl_seconds: options.auto_stop(),
                machine_type: options.size,
                environment: options.environment,
                no_env: options.no_env.then_some(true),
                ..Default::default()
            };
            let result = client.resume_sandbox(&id, &request).await?;
            status(&result.id, &result.status);
        }
        Command::Fork { id, options } => {
            let request = ForkRequest {
                ttl_seconds: options.auto_stop(),
                machine_type: options.size,
                environment: options.environment,
                no_env: options.no_env.then_some(true),
                ..Default::default()
            };
            let result = client.fork_sandbox(&id, &request, None).await?;
            status(&result.id, &result.status);
        }
        Command::Delete { id, .. } => {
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
        Command::Exec {
            id,
            command,
            cwd,
            timeout,
            detach,
        } => {
            let request = CommandRequest {
                command: shell_command(command),
                cwd,
                timeout_seconds: timeout,
            };
            if detach {
                let result = client.start_command(&id, &request).await?;
                if cli.json {
                    println!(
                        "{}",
                        json!({"processId":result.process_id,"pid":result.pid})
                    );
                } else {
                    println!("{}", result.process_id);
                }
            } else {
                let out = client.run_command(&id, &request).await?;
                if cli.json {
                    println!(
                        "{}",
                        json!({"stdout":out.stdout,"stderr":out.stderr,"exitCode":out.exit_code,
                        "success":out.success,"timedOut":out.timed_out,"signal":out.signal})
                    );
                } else {
                    print!("{}", out.stdout);
                    eprint!("{}", out.stderr);
                }
                let code = if out.timed_out {
                    124
                } else {
                    out.exit_code
                        .and_then(|n| u8::try_from(n).ok())
                        .unwrap_or(u8::from(!out.success))
                };
                return Ok(ExitCode::from(code));
            }
        }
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
        Command::Env(command) => command.run(&client, cli.org.as_deref(), cli.json).await?,
        Command::Files(command) => command.run(&client, cli.json).await?,
        Command::Snapshots(list) => list.run(&client, cli.json).await?,
        Command::Snapshot(snapshot) => snapshot.run(&client, cli.json).await?,
        Command::Login { .. } | Command::Logout | Command::Status | Command::Completions { .. } => {
            unreachable!()
        }
    }
    Ok(ExitCode::SUCCESS)
}
