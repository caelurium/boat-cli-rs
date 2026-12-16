use std::{
    collections::HashMap,
    io::{self, Write},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use boat_sdk::{
    Client,
    agents::{EventOrder, EventQuery, models::PromptRun},
    sandbox::resources::PageInfo,
};
use clap::Args;
use serde::Deserialize;
use serde_json::Value;
use tokio::time::sleep;

use super::show_run;

#[derive(Args)]
pub struct Events {
    id: String,
    /// Keep watching after printing the history.
    #[arg(short, long)]
    follow: bool,
    /// Limit to these conversations. Repeat for several.
    #[arg(long, visible_alias = "conversation", value_name = "CONVERSATION_ID")]
    convo: Vec<String>,
    /// Comma-separated event types, e.g. prompt,response.
    #[arg(long = "type")]
    types: Option<String>,
    /// Start after this event cursor.
    #[arg(long)]
    cursor: Option<String>,
}

impl Events {
    pub async fn run(self, client: &Client, json: bool) -> Result<()> {
        let mut feed = Feed::default();
        feed.query.conversation = (!self.convo.is_empty()).then(|| self.convo.join(","));
        feed.query.types = self.types;
        feed.query.cursor = self.cursor;
        loop {
            feed.read(client, &self.id, None, json, !self.follow)
                .await?;
            if !self.follow {
                return Ok(());
            }
            sleep(Duration::from_secs(1)).await;
        }
    }
}

pub(super) async fn follow_prompt(
    client: &Client,
    id: &str,
    conversation: Option<String>,
    mut run: PromptRun,
    json: bool,
) -> Result<()> {
    let mut feed = Feed::default();
    feed.query.conversation = conversation;
    feed.query.types = Some("response".into());
    loop {
        // Read once more after completion so the last response cannot race the status check.
        feed.read(client, id, Some(&run.prompt_id), json, run.done)
            .await?;
        if run.done {
            if json {
                show_run(&run, json);
            }
            ensure!(
                run.status == "finished",
                "prompt {} {}",
                run.prompt_id,
                run.status
            );
            return Ok(());
        }
        sleep(Duration::from_secs(1)).await;
        run = client.prompt_status(id, &run.prompt_id).await?.prompt_run;
    }
}

// Preserve harness-specific fields verbatim for JSONL. In-progress messages can
// change in place, so advancing past every delivered event would lose updates.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    events: Vec<Value>,
    page_info: Option<PageInfo>,
}

#[derive(Default)]
struct Feed {
    query: EventQuery,
    pending: HashMap<String, Value>,
}

impl Feed {
    async fn read(
        &mut self,
        client: &Client,
        id: &str,
        prompt: Option<&str>,
        json: bool,
        final_read: bool,
    ) -> Result<()> {
        self.query.sort = Some(EventOrder::Asc);
        let mut checkpoint = self.query.cursor.clone();
        let mut pending = HashMap::new();
        loop {
            let page: Page = client
                .get_json(&["sandboxes", id, "events"], &self.query)
                .await?;
            let mut out = io::stdout().lock();
            for event in page.events {
                let relevant = prompt.is_none_or(|p| event["taskId"] == p);
                let partial = relevant && !final_read && event["data"]["is_streaming"] == true;
                let key = event["id"].as_str().unwrap_or_default();
                if relevant {
                    let old = self.pending.get(key);
                    if old != Some(&event) || (final_read && !json && old.is_some()) {
                        print_event(&mut out, &event, old, json, prompt.is_some(), partial)?;
                    }
                }
                if partial || !pending.is_empty() {
                    ensure!(!key.is_empty(), "missing live event ID");
                    pending.insert(key.to_owned(), event);
                } else if !final_read {
                    let timestamp = event["timestamp"]
                        .as_i64()
                        .context("missing live event timestamp")?;
                    ensure!(!key.is_empty(), "missing live event ID");
                    checkpoint = Some(URL_SAFE_NO_PAD.encode(format!("{timestamp}:{key}")));
                }
            }
            out.flush()?;
            let Some(info) = page.page_info.filter(|p| p.has_more) else {
                break;
            };
            let cursor = info.next_cursor.context("missing event page cursor")?;
            ensure!(
                self.query.cursor.as_ref() != Some(&cursor),
                "repeated event page cursor"
            );
            self.query.cursor = Some(cursor);
            if pending.is_empty() {
                checkpoint = self.query.cursor.clone();
            }
        }
        self.pending = pending;
        self.query.cursor = checkpoint;
        Ok(())
    }
}

fn content(event: &Value) -> &str {
    let data = &event["data"];
    ["content", "prompt", "message"]
        .iter()
        .find_map(|key| data[key].as_str())
        .unwrap_or_default()
}

fn print_event(
    out: &mut impl Write,
    event: &Value,
    old: Option<&Value>,
    json: bool,
    reply: bool,
    partial: bool,
) -> Result<()> {
    if json {
        writeln!(out, "{event}")?;
        return Ok(());
    }
    let text = content(event);
    let previous = old.map(content).unwrap_or_default();
    if old.is_some_and(|e| e["data"]["is_streaming"] != true) && text == previous {
        return Ok(());
    }
    if !reply {
        // Keep simultaneous conversations on separate, labelled lines.
        if old.is_some() && text == previous {
            return Ok(());
        }
        write!(
            out,
            "[{} {}] ",
            event["conversationId"].as_str().unwrap_or("-"),
            event["type"].as_str().unwrap_or("-")
        )?;
    }
    write!(out, "{}", text.strip_prefix(previous).unwrap_or(text))?;
    let complete_line = !reply || (!partial && !text.is_empty());
    if complete_line && !text.ends_with('\n') {
        writeln!(out)?;
    }
    Ok(())
}
