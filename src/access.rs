use std::{
    io::{self, IsTerminal},
    num::NonZeroU16,
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use boat_sdk::{
    Client,
    access::{
        DesktopMode, HostPortRequest,
        models::{DesktopRequest, DesktopResponse},
    },
};
use clap::{Args, ValueEnum};
use reqwest::Url;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::{sleep, timeout};

pub fn open_browser(url: &Url) -> io::Result<()> {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    Command::new(opener)
        .arg(url.as_str())
        .env_remove("BOAT_API_KEY")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}

// Session links contain credentials. Validate before printing or handing to a system opener.
fn checked_url(raw: Option<String>) -> Result<Url> {
    let raw = raw.context("Boat did not return a URL")?;
    let url = Url::parse(&raw).context("invalid URL from Boat")?;
    ensure!(
        url.scheme() == "https"
            && url.username().is_empty()
            && url.password().is_none()
            && !raw.chars().any(char::is_control),
        "expected an HTTPS URL from Boat"
    );
    Ok(url)
}

fn present(url: &Url, open: bool, json: bool, details: Value) {
    if json {
        println!("{details}");
    } else {
        println!("{url}");
        if open && open_browser(url).is_err() {
            eprintln!("Could not launch the browser. Open the link above.");
        }
    }
}

#[derive(Args)]
pub struct Host {
    id: String,
    /// Port inside the sandbox.
    port: NonZeroU16,
    /// Publish without a token or cookie.
    #[arg(long, conflicts_with = "private")]
    public: bool,
    /// Require a token (default).
    #[arg(long)]
    private: bool,
    /// Relay to a service bound only to the sandbox's loopback interface.
    #[arg(long)]
    localhost: bool,
    /// Display title for this service.
    #[arg(long)]
    title: Option<String>,
    /// Open the URL in your browser.
    #[arg(long, conflicts_with = "json")]
    open: bool,
}

impl Host {
    pub async fn run(self, client: &Client, json: bool) -> Result<()> {
        let request = HostPortRequest {
            port: self.port.get().into(),
            public: Some(self.public),
            localhost: self.localhost.then_some(true),
            title: self.title,
        };
        let result = client.host_port(&self.id, &request).await?;
        ensure!(
            result.ok && result.success != Some(false),
            "Boat could not host the port"
        );
        let url = checked_url(result.url)?;
        present(
            &url,
            self.open,
            json,
            json!({
                "url":url.as_str(), "port":result.port.unwrap_or(self.port.get().into()),
                "isProtected":result.is_protected,"access":result.access,"localhost":result.localhost.unwrap_or(self.localhost)
            }),
        );
        Ok(())
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Theme {
    Light,
    Dark,
}

#[derive(Args)]
pub struct Desktop {
    id: String,
    /// Use a light or dark viewer.
    #[arg(long, conflicts_with = "vnc")]
    theme: Option<Theme>,
    /// Request a private noVNC session and wait for it to be ready.
    #[arg(long)]
    vnc: bool,
    /// Only print the URL. Also the default when stdout is redirected.
    #[arg(long)]
    no_browser: bool,
}

impl Desktop {
    async fn ready(&self, client: &Client) -> Result<DesktopResponse> {
        let mode = match self.theme {
            Some(Theme::Light) => DesktopMode::Light,
            Some(Theme::Dark) => DesktopMode::Dark,
            None if self.vnc => DesktopMode::Vnc,
            None => DesktopMode::Default,
        };
        loop {
            let result = client
                .desktop(&self.id, mode, &DesktopRequest::default())
                .await?;
            if !self.vnc || result.provisioning != Some(true) {
                return Ok(result);
            }
            sleep(Duration::from_secs(2)).await;
        }
    }

    pub async fn run(self, client: &Client, json: bool) -> Result<()> {
        let result = timeout(Duration::from_secs(90), self.ready(client))
            .await
            .context("timed out waiting for the Boat desktop")??;
        ensure!(
            result.ok && result.success != Some(false),
            "Boat could not start the desktop"
        );
        let url = checked_url(result.desktop_url)?;
        let open = !self.no_browser && io::stdout().is_terminal();
        present(
            &url,
            open,
            json,
            json!({"desktopUrl":url.as_str(),"mode":result.mode,"ip":result.ip}),
        );
        Ok(())
    }
}

#[derive(Args)]
pub struct Browser {
    id: String,
    /// Absolute Chrome profile directory on the sandbox, e.g. /data/chrome.
    #[arg(long, value_parser = profile)]
    profile: Option<String>,
    /// Open the session in your browser.
    #[arg(long, conflicts_with = "json")]
    open: bool,
}

fn profile(value: &str) -> Result<String, String> {
    if !Path::new(value).is_absolute() {
        return Err("expected an absolute sandbox path".into());
    }
    Ok(value.to_owned())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BrowserResponse {
    ok: bool,
    success: Option<bool>,
    browser_url: Option<String>,
}

impl Browser {
    pub async fn run(self, client: &Client, json: bool) -> Result<()> {
        // The SDK has no typed browser endpoint yet. Never substitute a desktop URL.
        let body = match self.profile {
            Some(path) => json!({"chromeProfileDir":path}),
            None => json!({}),
        };
        let result: BrowserResponse = client
            .post_json(&["sandboxes", &self.id, "browser"], &body)
            .await?;
        ensure!(
            result.ok && result.success != Some(false),
            "Boat could not start Chrome"
        );
        let url = checked_url(result.browser_url)?;
        present(&url, self.open, json, json!({"browserUrl":url.as_str()}));
        Ok(())
    }
}
