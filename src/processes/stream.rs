use std::{
    io::{self, Write},
    process::ExitCode,
};

use anyhow::{Context, Result, bail};
use boat_sdk::{
    Client,
    commands::{CommandFrame as Frame, CommandStream, OutputOffsets},
};
use serde_json::{Value, json};

pub(super) async fn follow(
    client: &Client,
    id: &str,
    process: Option<u64>,
    mut stream: CommandStream,
    json: bool,
) -> Result<ExitCode> {
    loop {
        let frame = stream
            .next_frame()
            .await?
            .context("command stream ended before exit")?;
        if json {
            let mut out = io::stdout().lock();
            writeln!(out, "{}", as_json(&frame)?)?;
            out.flush()?;
        }
        match frame {
            Frame::Stdout { data, .. } if !json => super::write_output(&data, "")?,
            Frame::Stderr { data, .. } if !json => super::write_output("", &data)?,
            Frame::Reconnect {
                stdout_offset,
                stderr_offset,
            } => {
                let process = process.context("unexpected reconnect in foreground stream")?;
                let offsets = OutputOffsets {
                    stdout_offset: Some(stdout_offset),
                    stderr_offset: Some(stderr_offset),
                };
                stream = client.attach_command(id, process, &offsets).await?;
            }
            Frame::Exit {
                exit_code,
                success,
                timed_out,
                status,
                signal,
                ..
            } => {
                if !json && exit_code.is_none() && !success.unwrap_or(false) {
                    eprintln!(
                        "Command ended: {}",
                        signal.or(status).as_deref().unwrap_or("no exit code")
                    );
                }
                return Ok(super::exit_code(
                    exit_code.map(i64::from),
                    success.unwrap_or(false),
                    timed_out.unwrap_or(false),
                ));
            }
            Frame::Error { error, message, .. } => bail!("{error}: {message}"),
            _ => {}
        }
    }
}

fn as_json(frame: &Frame) -> Result<Value> {
    Ok(match frame {
        Frame::Started { command_id } => json!({"type":"started","commandId":command_id}),
        Frame::Attached {
            process_id,
            stdout_offset,
            stderr_offset,
        } => {
            json!({"type":"attached","processId":process_id,"stdoutOffset":stdout_offset,"stderrOffset":stderr_offset})
        }
        Frame::Stdout { data, next_offset } => {
            json!({"type":"stdout","data":data,"nextOffset":next_offset})
        }
        Frame::Stderr { data, next_offset } => {
            json!({"type":"stderr","data":data,"nextOffset":next_offset})
        }
        Frame::Heartbeat => json!({"type":"heartbeat"}),
        Frame::Reconnect {
            stdout_offset,
            stderr_offset,
        } => json!({"type":"reconnect","stdoutOffset":stdout_offset,"stderrOffset":stderr_offset}),
        Frame::Exit {
            exit_code,
            success,
            timed_out,
            status,
            signal,
            stdout_offset,
            stderr_offset,
        } => json!({"type":"exit","exitCode":exit_code,"success":success,"timedOut":timed_out,
                "status":status,"signal":signal,"stdoutOffset":stdout_offset,"stderrOffset":stderr_offset}),
        Frame::Error {
            error,
            message,
            retryable,
            stdout_offset,
            stderr_offset,
        } => json!({"type":"error","error":error,"message":message,"retryable":retryable,
                "stdoutOffset":stdout_offset,"stderrOffset":stderr_offset}),
        _ => bail!("unrecognized command stream frame"),
    })
}
