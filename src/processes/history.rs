use std::{
    io::{self, Write},
    time::Duration,
};

use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use boat_sdk::{
    Client,
    commands::{HistoryQuery, LogChannel, LogEncoding, LogsQuery},
};
use clap::Args;
use serde_json::json;

#[derive(Args)]
pub struct History {
    id: String,
    /// Read stored output for this command ID (cmd_...).
    command_id: Option<String>,
    /// Select the command's stderr instead of stdout.
    #[arg(long, requires = "command_id")]
    stderr: bool,
    /// Keep reading until the command ends.
    #[arg(short, long, requires = "command_id")]
    follow: bool,
    /// Number of records to list (default 20).
    #[arg(long,conflicts_with="command_id",value_parser=clap::value_parser!(u32).range(1..=100))]
    limit: Option<u32>,
    /// Comma-separated modes: commands, process, sync, detached, stream.
    #[arg(long, conflicts_with = "command_id")]
    mode: Option<String>,
    /// Filter by command text.
    #[arg(long, conflicts_with = "command_id")]
    search: Option<String>,
    /// Continue from a previous JSON listing's nextCursor.
    #[arg(long, conflicts_with = "command_id")]
    cursor: Option<String>,
}

impl History {
    pub async fn run(self, client: &Client, json: bool) -> Result<()> {
        if let Some(command_id) = self.command_id {
            return logs(
                client,
                &self.id,
                &command_id,
                self.stderr,
                self.follow,
                json,
            )
            .await;
        }
        let query = HistoryQuery {
            mode: self.mode,
            q: self.search,
            limit: self.limit,
            cursor: self.cursor,
        };
        let page = client.command_history(&self.id, &query).await?;
        if json {
            let rows: Vec<_> = page.commands.iter().map(|c|json!({
                "commandId":c.command_id,"sandboxId":c.sandbox_id,"command":c.command,"cwd":c.cwd,
                "mode":c.mode,"processId":c.process_id,"status":c.status,"exitCode":c.exit_code,
                "signal":c.signal,"startedAt":c.started_at,"finishedAt":c.finished_at,
                "stdoutBytes":c.stdout_bytes,"stderrBytes":c.stderr_bytes,"outputTruncated":c.output_truncated
            })).collect();
            println!("{}", json!({"commands":rows,"nextCursor":page.next_cursor}));
        } else {
            println!("COMMAND ID\tPROCESS ID\tMODE\tSTATUS\tEXIT\tCOMMAND");
            for c in page.commands {
                let process = c
                    .process_id
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "-".into());
                let code = c
                    .exit_code
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "-".into());
                println!(
                    "{}\t{process}\t{}\t{}\t{code}\t{}",
                    c.command_id, c.mode, c.status, c.command
                );
            }
        }
        Ok(())
    }
}

async fn logs(
    client: &Client,
    id: &str,
    command_id: &str,
    stderr: bool,
    follow: bool,
    json: bool,
) -> Result<()> {
    let mut query = LogsQuery {
        stream: Some(if stderr {
            LogChannel::Stderr
        } else {
            LogChannel::Stdout
        }),
        encoding: Some(if json {
            LogEncoding::Utf8
        } else {
            LogEncoding::Base64
        }),
        offset: Some(0),
        limit: None,
    };
    loop {
        let page = client.command_logs(id, command_id, &query).await?;
        let requested = query.offset.unwrap_or_default();
        ensure!(
            page.offset >= requested && page.next_offset >= page.offset,
            "invalid log offsets"
        );
        if page.offset > requested && !json {
            eprintln!(
                "Boat did not retain {} bytes of output",
                page.offset - requested
            );
        }
        {
            let mut out = io::stdout().lock();
            if json {
                if !page.data.is_empty() || page.done || !follow {
                    writeln!(
                        out,
                        "{}",
                        json!({"commandId":page.command_id,"stream":page.stream,
                        "offset":page.offset,"nextOffset":page.next_offset,"size":page.size,
                        "encoding":page.encoding,"data":page.data,"done":page.done})
                    )?;
                }
            } else {
                ensure!(page.encoding == "base64", "unexpected log encoding");
                out.write_all(&STANDARD.decode(page.data)?)?;
            }
            out.flush()?;
        }
        if page.done {
            break;
        }
        if page.next_offset >= page.size {
            if !follow {
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        } else {
            ensure!(page.next_offset > requested, "log cursor did not advance");
        }
        query.offset = Some(page.next_offset);
    }
    Ok(())
}
