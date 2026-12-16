use crate::auth::Api;
use anyhow::{Context, Result, ensure};
use boat_sdk::Client;
use serde_json::{Value, json};

pub async fn visibility(client: &Client, id: &str, shared: bool, json: bool) -> Result<()> {
    let action = if shared { "share" } else { "unshare" };
    let response: Value = client
        .post_json(&["sandboxes", id, action], &json!({}))
        .await?;
    if json {
        println!("{response}");
    } else {
        let fallback = if shared { "shared" } else { "private" };
        println!("{id}  {}", response["message"].as_str().unwrap_or(fallback));
        if response["restartRequired"] == true {
            eprintln!("Stop and resume {id} before teammates can use it.");
        }
    }
    Ok(())
}

pub(super) async fn create(client: &Client, name: &str, json: bool) -> Result<()> {
    let response: Value = client
        .post_json(&["saved-snapshots", name, "shares"], &json!({}))
        .await?;
    let code = response["shareCode"]
        .as_str()
        .context("missing share code")?;
    if json {
        println!("{response}");
    } else {
        println!("{code}");
    }
    Ok(())
}

pub(super) async fn list(client: &Client, name: &str, json: bool) -> Result<()> {
    let response: Value = client
        .get_json(&["saved-snapshots", name, "shares"], &())
        .await?;
    let shares = response["shares"].as_array().context("missing shares")?;
    if json {
        println!("{response}");
    } else {
        println!("ID\tPREFIX\tSTATUS\tUSES\tCREATED");
        for s in shares {
            let field = |key: &str| s[key].as_str().unwrap_or("-");
            println!(
                "{}\t{}\t{}\t{}\t{}",
                field("id"),
                field("codePrefix"),
                field("status"),
                s["useCount"],
                field("createdAt")
            );
        }
    }
    Ok(())
}

pub(super) async fn revoke(api: &Api<'_>, name: &str, share_id: &str, json: bool) -> Result<()> {
    let response = api
        .request(
            reqwest::Method::DELETE,
            &["saved-snapshots", name, "shares", share_id],
        )?
        .send()
        .await?
        .error_for_status()?;
    ensure!(response.status().is_success(), "share revocation refused");
    let data: Value = serde_json::from_slice(&response.bytes().await?)?;
    ensure!(data["ok"] == true, "could not revoke snapshot share");
    if json {
        println!("{data}");
    } else {
        println!("{share_id}  revoked");
    }
    Ok(())
}
