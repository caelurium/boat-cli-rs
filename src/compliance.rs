use crate::{
    auth::{Api, send},
    org,
};
use anyhow::{Context, Result, ensure};
use boat_sdk::Client;
use clap::{Args, Subcommand};
use reqwest::{Method, RequestBuilder};
use serde_json::{Value, json};
use std::{io::Write, path::PathBuf};

#[derive(Subcommand)]
pub enum Deletion {
    Status { id: String },
}

#[derive(Subcommand)]
pub enum Retention {
    Status,
    /// Delete archived data and delete future sandbox data on stop. Requires BOAT_SESSION_TOKEN.
    Enable {
        #[arg(long, required = true)]
        yes: bool,
    },
}

#[derive(Subcommand)]
pub enum Dpa {
    Text,
    /// Download the standard agreement PDF.
    Download {
        #[arg(short = 'o', long, default_value = "boat-dpa.pdf")]
        output_file: PathBuf,
    },
    /// Preview the agreement. Include --yes to send the signature link.
    Send(Box<Agreement>),
    Resend {
        id: Option<String>,
    },
    Cancel {
        id: Option<String>,
    },
}

#[derive(Args)]
pub struct Agreement {
    #[arg(long)]
    company: String,
    #[arg(long)]
    address: String,
    #[arg(long)]
    country: String,
    #[arg(long,value_parser=["controller","processor","both"])]
    role: String,
    #[arg(long)]
    signer: String,
    #[arg(long)]
    signer_title: String,
    #[arg(long)]
    signer_email: String,
    #[arg(long)]
    privacy_email: Option<String>,
    #[arg(long)]
    security_email: Option<String>,
    #[arg(long, requires = "contract_date")]
    contract_title: Option<String>,
    #[arg(long, requires = "contract_title")]
    contract_date: Option<String>,
    #[arg(long)]
    yes: bool,
}

#[derive(Subcommand)]
pub enum Processors {
    Download {
        #[arg(long)]
        version: Option<String>,
        #[arg(short = 'o', long)]
        output_file: Option<PathBuf>,
    },
    #[command(subcommand)]
    Notify(Contact),
    Object {
        version: String,
        #[arg(long)]
        reason: String,
    },
}

#[derive(Subcommand)]
pub enum Contact {
    Add { email: String },
    Remove { email: String },
}

pub fn show(data: Value, json: bool) {
    if json {
        println!("{data}");
    } else {
        println!("{data:#}");
    }
}

async fn pdf(request: RequestBuilder, path: PathBuf) -> Result<Value> {
    let response = request.send().await?.error_for_status()?;
    ensure!(response.status().is_success(), "PDF request refused");
    let bytes = response.bytes().await?;
    ensure!(bytes.starts_with(b"%PDF-"), "expected PDF response");
    let mut temp =
        tempfile::NamedTempFile::new_in(path.parent().context("missing output directory")?)?;
    temp.write_all(&bytes)?;
    temp.persist_noclobber(&path)?;
    Ok(json!({"saved":path,"bytes":bytes.len()}))
}

async fn team(c: &Client, org: Option<&str>) -> Result<Option<String>> {
    match org {
        None | Some("personal") => Ok(None),
        Some(name) => Ok(Some(org::select(
            &c.list_organizations().await?.orgs,
            Some(name),
        )?)),
    }
}

fn scoped(mut body: Value, team: &Option<String>) -> Value {
    if let Some(id) = team {
        body["teamId"] = json!(id);
    }
    body
}

pub async fn dpa(
    api: &Api<'_>,
    c: &Client,
    org: Option<&str>,
    action: Option<Dpa>,
    json: bool,
) -> Result<()> {
    let team = team(c, org).await?;
    let status = async || {
        send(
            api.cli_request(Method::GET, &["billing", "dpa"])?
                .query(&[("teamId", &team)]),
            None,
        )
        .await
    };
    let result = match action {
        None => status().await?,
        Some(Dpa::Text) => {
            let response = api
                .cli_request(Method::GET, &["billing", "dpa", "agreement.txt"])?
                .send()
                .await?
                .error_for_status()?;
            ensure!(response.status().is_success(), "agreement request refused");
            let text = response.text().await?;
            if !json {
                println!("{text}");
                return Ok(());
            }
            json!({"text":text})
        }
        Some(Dpa::Download { output_file }) => {
            pdf(
                api.cli_request(Method::GET, &["billing", "dpa", "agreement.pdf"])?,
                output_file,
            )
            .await?
        }
        Some(Dpa::Send(a)) => {
            let mut body = scoped(
                json!({"legalName":a.company,"address":a.address,"country":a.country,"role":a.role,
                "signerEmail":a.signer_email,"signerName":a.signer,"signerTitle":a.signer_title,
                "incidentEmail":a.security_email.as_ref().unwrap_or(&a.signer_email),
                "noticeEmail":a.privacy_email.as_ref().unwrap_or(&a.signer_email),
                "agreement":if a.contract_title.is_some(){"msa"}else{"terms"},
                "msaTitle":a.contract_title,"msaDate":a.contract_date,"specialTerms":false}),
                &team,
            );
            let preview = send(
                api.cli_request(Method::POST, &["billing", "dpa", "preview"])?,
                Some(body.clone()),
            )
            .await?;
            if a.yes {
                body["sha256"] = json!(
                    preview["sha256"]
                        .as_str()
                        .filter(|v| !v.is_empty())
                        .context("agreement preview missing digest")?
                );
                send(
                    api.cli_request(Method::POST, &["billing", "dpa", "send"])?,
                    Some(body),
                )
                .await?
            } else {
                preview
            }
        }
        Some(op @ (Dpa::Resend { .. } | Dpa::Cancel { .. })) => {
            let (verb, id) = match op {
                Dpa::Resend { id } => ("resend", id),
                Dpa::Cancel { id } => ("cancel", id),
                _ => unreachable!(),
            };
            let id = match id {
                Some(id) => id,
                None => {
                    let data = status().await?;
                    let mut pending = ["agreements", "requests", "dpas"]
                        .iter()
                        .filter_map(|k| data[k].as_array())
                        .flatten()
                        .filter(|d| {
                            matches!(
                                d["status"].as_str(),
                                Some("pending" | "sent" | "awaiting_signature")
                            )
                        });
                    let row = pending.next().context("specify a pending DPA ID")?;
                    ensure!(
                        pending.next().is_none(),
                        "multiple agreements; specify a DPA ID"
                    );
                    row["id"].as_str().context("missing DPA ID")?.to_owned()
                }
            };
            send(
                api.cli_request(Method::POST, &["billing", "dpa", &id, verb])?,
                Some(scoped(json!({}), &team)),
            )
            .await?
        }
    };
    show(result, json);
    Ok(())
}

pub async fn processors(
    api: &Api<'_>,
    c: &Client,
    org: Option<&str>,
    action: Option<Processors>,
    json: bool,
) -> Result<()> {
    let team = team(c, org).await?;
    let get = |path: &[&str]| -> Result<_> {
        Ok(api
            .cli_request(Method::GET, path)?
            .query(&[("teamId", &team)]))
    };
    let list = async || send(get(&["billing", "subprocessors"])?, None).await;
    let result = match action {
        None => list().await?,
        Some(Processors::Download {
            version,
            output_file,
        }) => {
            let version = match version {
                Some(v) => v,
                None => list().await?["current"]["version"]
                    .as_str()
                    .context("missing subprocessor version")?
                    .to_owned(),
            };
            ensure!(
                version
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)),
                "invalid version"
            );
            let path =
                output_file.unwrap_or_else(|| format!("boat-subprocessors-{version}.pdf").into());
            pdf(get(&["billing", "subprocessors", &version, "pdf"])?, path).await?
        }
        Some(Processors::Notify(contact)) => {
            let (email, remove) = match contact {
                Contact::Add { email } => (email, false),
                Contact::Remove { email } => (email, true),
            };
            send(
                api.cli_request(Method::POST, &["billing", "subprocessors", "contacts"])?,
                Some(scoped(json!({"email":email,"remove":remove}), &team)),
            )
            .await?
        }
        Some(Processors::Object { version, reason }) => {
            send(
                api.cli_request(Method::POST, &["billing", "subprocessors", "objections"])?,
                Some(scoped(json!({"version":version,"reason":reason}), &team)),
            )
            .await?
        }
    };
    show(result, json);
    Ok(())
}
