mod events;

use std::io::{self, Read};

use anyhow::{Result, ensure};
use boat_sdk::{
    Client,
    agents::{PromptRequest, models::PromptRun},
};
use clap::Args;
use serde_json::json;

pub use events::Events;

#[derive(Args)]
pub struct Prompt {
    id: String,
    /// Agent harness (defaults to the Agents dashboard selection).
    #[arg(long)]
    provider: Option<String>,
    #[arg(long)]
    model: Option<String>,
    #[arg(long)]
    reasoning_effort: Option<String>,
    /// Request fast mode on supported models.
    #[arg(long)]
    fast: bool,
    /// Start a separate conversation.
    #[arg(long, conflicts_with = "resume")]
    new: bool,
    /// Continue this conversation instead of the most recently active one.
    #[arg(long, value_name = "CONVERSATION_ID")]
    resume: Option<String>,
    /// Print the prompt ID and exit without waiting for the reply.
    #[arg(long)]
    pub(crate) detach: bool,
    /// Task text, or - to read from stdin.
    #[arg(required = true)]
    prompt: Vec<String>,
}

fn text(words: Vec<String>) -> Result<String> {
    let mut text = words.join(" ");
    if text == "-" {
        text.clear();
        io::stdin().read_to_string(&mut text)?;
    }
    ensure!(!text.trim().is_empty(), "expected a non-empty message");
    Ok(text)
}

impl Prompt {
    pub async fn run(self, client: &Client, json: bool) -> Result<()> {
        let request = PromptRequest {
            prompt: text(self.prompt)?,
            provider: self.provider,
            model: self.model,
            reasoning_effort: self.reasoning_effort,
            fast: self.fast.then_some(true),
            new_conversation: self.new.then_some(true),
            conversation_id: self.resume,
        };
        let queued = client.prompt(&self.id, &request).await?;
        let conversation = queued
            .conversation_id
            .or(queued.prompt_run.conversation_id.clone());
        if json {
            println!(
                "{}",
                json!({"type":queued.kind,"promptId":queued.prompt_id,
                "conversationId":conversation,"status":queued.status,"provider":queued.provider,
                "model":queued.model,"reasoningEffort":queued.reasoning_effort,"fast":queued.fast})
            );
        } else if self.detach {
            println!("{}", queued.prompt_id);
        } else {
            eprintln!("Prompt: {}", queued.prompt_id);
            if let Some(id) = &conversation {
                eprintln!("Conversation: {id}");
            }
        }
        if self.detach {
            return Ok(());
        }
        events::follow_prompt(client, &self.id, conversation, queued.prompt_run, json).await
    }
}

fn show_run(run: &PromptRun, json: bool) {
    if json {
        println!(
            "{}",
            json!({"type":"prompt.status","promptId":run.prompt_id,
            "conversationId":run.conversation_id,"sandboxId":run.sandbox_id,
            "done":run.done,"status":run.status,"createdAt":run.created_at,"model":run.model})
        );
    } else {
        println!("{}  {}", run.prompt_id, run.status);
    }
}

pub async fn status(client: &Client, id: &str, prompt: &str, json: bool) -> Result<()> {
    show_run(&client.prompt_status(id, prompt).await?.prompt_run, json);
    Ok(())
}

#[derive(Args)]
pub struct Target {
    id: String,
    #[arg(long,visible_alias="conversation",value_name="CONVERSATION_ID",value_parser=clap::builder::NonEmptyStringValueParser::new())]
    convo: Option<String>,
}

impl Target {
    pub async fn steer(self, client: &Client, message: Vec<String>, json: bool) -> Result<()> {
        let s = client
            .steer(&self.id, self.convo.as_deref(), &text(message)?)
            .await?;
        if json {
            println!(
                "{}",
                json!({"conversationId":s.conversation_id,"promptId":s.prompt_id,
                "native":s.native,"mode":s.mode,"status":s.status})
            );
        } else {
            println!("{}  {}", s.conversation_id, s.status);
        }
        Ok(())
    }

    pub async fn interrupt(self, client: &Client, json: bool) -> Result<()> {
        let s = client.interrupt(&self.id, self.convo.as_deref()).await?;
        if json {
            println!(
                "{}",
                json!({"id":s.id,"conversationId":self.convo,"status":s.status})
            );
        } else {
            println!("{}  {}", self.convo.as_deref().unwrap_or(&s.id), s.status);
        }
        Ok(())
    }
}

pub async fn conversations(client: &Client, id: &str, json: bool) -> Result<()> {
    let rows = client.conversations(id).await?.conversations;
    if json {
        let rows:Vec<_> = rows.iter().map(|c|json!({
            "id":c.id,"createdAt":c.created_at,"lastPromptAt":c.last_prompt_at,
            "prompts":c.prompts,"running":c.running,"lastHarness":c.last_harness,
            "lastModel":c.last_model,"current":c.current,"lastPromptPreview":c.last_prompt_preview
        })).collect();
        println!("{}", json!(rows));
    } else {
        println!("ID\tLAST ACTIVE\tPROMPTS\tSTATE\tPROVIDER\tMODEL\tLAST PROMPT");
        for c in rows {
            println!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}",
                c.id,
                c.last_prompt_at.as_deref().unwrap_or("-"),
                c.prompts,
                if c.running { "running" } else { "idle" },
                c.last_harness.as_deref().unwrap_or("-"),
                c.last_model.as_deref().unwrap_or("-"),
                c.last_prompt_preview.unwrap_or_default()
            );
        }
    }
    Ok(())
}
