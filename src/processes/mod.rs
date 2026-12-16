mod history;
mod stream;

use std::{
    io::{self, Write},
    process::ExitCode,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use boat_sdk::{
    Client,
    commands::{CommandRequest, OutputOffsets},
};
use clap::{ArgGroup, Args};
use serde_json::{Value, json};

pub use history::History;

#[derive(Args)]
#[command(
    override_usage = "boatr exec [OPTIONS] <ID> <COMMAND>...\n       boatr exec [OPTIONS] <ID> <--status|--attach|--kill> <PROCESS_ID>"
)]
#[command(group(ArgGroup::new("operation").required(true).args(["command", "status", "kill", "attach"])))]
pub struct Exec {
    id: String,
    /// Working directory in the sandbox.
    #[arg(long, requires = "command")]
    cwd: Option<String>,
    /// Seconds before timeout. Zero runs without a limit.
    #[arg(long, requires = "command")]
    timeout: Option<u32>,
    /// Start in the background and print the Boat process ID.
    #[arg(long, requires = "command", conflicts_with = "stream")]
    detach: bool,
    /// Print output as it arrives. With --json, emit one frame per line.
    #[arg(long, requires = "command")]
    stream: bool,
    /// Show status and recent output of a detached process.
    #[arg(long, value_name = "PROCESS_ID")]
    status: Option<u64>,
    /// Stop a detached process and its descendants.
    #[arg(long, value_name = "PROCESS_ID")]
    kill: Option<u64>,
    /// Follow a detached process from the beginning and return its exit code.
    #[arg(long, value_name = "PROCESS_ID")]
    attach: Option<u64>,
    #[arg(trailing_var_arg = true)]
    command: Vec<String>,
}

impl Exec {
    pub fn job(id: String, command: Vec<String>, cwd: Option<String>, timeout: u32) -> Self {
        Self {
            id,
            command,
            cwd,
            timeout: Some(timeout),
            stream: true,
            detach: false,
            status: None,
            kill: None,
            attach: None,
        }
    }

    pub async fn run(self, client: &Client, json: bool) -> Result<ExitCode> {
        let id = &self.id;
        if let Some(process) = self.status {
            let s = client
                .command_status(id, process, &Default::default())
                .await?;
            if json {
                println!(
                    "{}",
                    json!({"processId":s.process_id,"pid":s.pid,"command":s.command,
                    "status":s.status,"running":s.running,"known":s.known,"exitCode":s.exit_code,
                    "signal":s.signal,"stdout":s.stdout,"stderr":s.stderr,
                    "stdoutTruncated":s.stdout_truncated,"stderrTruncated":s.stderr_truncated,
                    "startedAt":s.started_at,"finishedAt":s.finished_at})
                );
            } else {
                eprint!("Process {}: {}", s.process_id, s.status);
                if let Some(code) = s.exit_code {
                    eprint!(" (exit {code})");
                }
                eprintln!();
                write_output(&s.stdout, &s.stderr)?;
            }
            return Ok(ExitCode::SUCCESS);
        }
        if let Some(process) = self.kill {
            let s = client.stop_command(id, process).await?;
            if json {
                println!(
                    "{}",
                    json!({"processId":s.process_id,"signaled":s.signaled,"running":s.running})
                );
            } else {
                println!(
                    "Process {}: {}",
                    s.process_id,
                    if s.signaled {
                        "stopped"
                    } else {
                        "already ended"
                    }
                );
            }
            return Ok(ExitCode::SUCCESS);
        }
        if let Some(process) = self.attach {
            return attach(client, id, process, json).await;
        }
        // Boat only accepts 1–600 seconds for foreground requests. Start longer
        // jobs once and attach to that process instead of replaying the command.
        let long = matches!(self.timeout, Some(0 | 601..));
        ensure!(
            !self.detach || self.timeout.unwrap_or(0) <= 600,
            "--detach cannot enforce a client-side timeout above 600 seconds"
        );
        let request = CommandRequest {
            command: crate::shell_command(self.command),
            cwd: self.cwd,
            timeout_seconds: self.timeout.filter(|_| !long),
        };
        if self.detach || long {
            let s = client.start_command(id, &request).await?;
            ensure!(s.success, "Boat could not start the process");
            if self.detach {
                if json {
                    println!(
                        "{}",
                        json!({"processId":s.process_id,"pid":s.pid,"commandId":s.command_id})
                    );
                } else {
                    println!("{}", s.process_id);
                }
                return Ok(ExitCode::SUCCESS);
            }
            let process = s.process_id;
            if json {
                println!(
                    "{}",
                    json!({"type":"started","commandId":s.command_id,"processId":process})
                );
            } else {
                eprintln!("Boat process: {process}");
            }
            let follow = attach(client, id, process, json);
            let seconds = self.timeout.unwrap_or_default();
            if seconds == 0 {
                return follow.await;
            }
            return match tokio::time::timeout(Duration::from_secs(seconds.into()), follow).await {
                Ok(result) => result,
                Err(_) => {
                    client
                        .stop_command(id, process)
                        .await
                        .with_context(|| format!("timed out; could not stop process {process}"))?;
                    if json {
                        println!("{}", json!({"type":"exit","timedOut":true,"success":false}));
                    } else {
                        eprintln!("Process {process} timed out");
                    }
                    Ok(ExitCode::from(124))
                }
            };
        }
        if self.stream {
            let stream = client.stream_command(id, &request).await?;
            return stream::follow(client, id, None, stream, json).await;
        }
        let out = client.run_command(id, &request).await?;
        if json {
            println!(
                "{}",
                json!({"stdout":out.stdout,"stderr":out.stderr,"exitCode":out.exit_code,
                "success":out.success,"timedOut":out.timed_out,"signal":out.signal,"commandId":out.command_id})
            );
        } else {
            write_output(&out.stdout, &out.stderr)?;
        }
        Ok(exit_code(out.exit_code, out.success, out.timed_out))
    }
}

async fn attach(client: &Client, id: &str, process: u64, json: bool) -> Result<ExitCode> {
    let offsets = OutputOffsets {
        stdout_offset: Some(0),
        stderr_offset: Some(0),
    };
    let stream = client.attach_command(id, process, &offsets).await?;
    stream::follow(client, id, Some(process), stream, json).await
}

fn exit_code(code: Option<i64>, success: bool, timed_out: bool) -> ExitCode {
    if timed_out {
        return ExitCode::from(124);
    }
    ExitCode::from(
        code.and_then(|n| u8::try_from(n).ok())
            .unwrap_or(u8::from(!success)),
    )
}

fn write_output(stdout: &str, stderr: &str) -> Result<()> {
    if !stdout.is_empty() {
        let mut out = io::stdout().lock();
        out.write_all(stdout.as_bytes())?;
        out.flush()?;
    }
    if !stderr.is_empty() {
        let mut err = io::stderr().lock();
        err.write_all(stderr.as_bytes())?;
        err.flush()?;
    }
    Ok(())
}

pub async fn ps(client: &Client, id: &str, json: bool) -> Result<()> {
    let sample = client.processes(id).await?;
    if json {
        let rows: Vec<Value> = sample.processes.iter().map(|p|json!({
            "pid":p.pid,"parentPid":p.parent_pid,"user":p.user,"cpuPercent":p.cpu_percent,
            "memoryMB":p.memory_mb,"startedAt":p.started_at,"command":p.command,"commandId":p.command_id
        })).collect();
        println!(
            "{}",
            json!({"live":sample.live,"sampledAt":sample.sampled_at,"total":sample.total,"processes":rows})
        );
    } else {
        if !sample.live {
            eprintln!(
                "Last stored sample: {}",
                sample.sampled_at.as_deref().unwrap_or("time unknown")
            );
        }
        println!("PID\tUSER\tCPU%\tMEM(MB)\tCOMMAND");
        let metric = |v: Option<f64>| v.map_or_else(|| "-".to_owned(), |n| format!("{n:.1}"));
        for p in sample.processes {
            println!(
                "{}\t{}\t{}\t{}\t{}",
                p.pid,
                p.user.as_deref().unwrap_or("-"),
                metric(p.cpu_percent),
                metric(p.memory_mb),
                p.command
            );
        }
    }
    Ok(())
}
