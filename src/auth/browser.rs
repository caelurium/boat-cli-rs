use std::{
    process::{Command, Stdio},
    time::Duration,
};

use anyhow::{Context, Result};
use reqwest::Url;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    time::timeout,
};

use super::REDIRECT;

pub(super) async fn authorize(url: &Url, no_browser: bool) -> Result<String> {
    let redirect = Url::parse(REDIRECT)?;
    let port = redirect.port().context("missing redirect port")?;
    let listener = TcpListener::bind(("127.0.0.1", port))
        .await
        .with_context(|| format!("cannot listen on localhost:{port}; is another login running?"))?;
    let state = url
        .query_pairs()
        .find(|(key, _)| key == "state")
        .context("missing OAuth state")?
        .1;
    eprintln!("Sign in to Boat in your browser:\n{url}");
    if !no_browser {
        let opener = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        if Command::new(opener)
            .arg(url.as_str())
            .env_remove("BOAT_API_KEY")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_err()
        {
            eprintln!("Open the link above to continue.");
        }
    }
    timeout(Duration::from_secs(300), wait(&listener, &state))
        .await
        .context("Boat login expired; run boatr login again")?
}

async fn wait(listener: &TcpListener, state: &str) -> Result<String> {
    loop {
        let (mut stream, _) = listener.accept().await?;
        if let Ok(Ok(Some(url))) =
            timeout(Duration::from_secs(3), callback(&mut stream, state)).await
        {
            return Ok(url);
        }
    }
}

async fn callback(stream: &mut TcpStream, state: &str) -> Result<Option<String>> {
    let mut reader = BufReader::new(stream.take(16 * 1024));
    let mut line = String::new();
    reader.read_line(&mut line).await?;
    let target = line
        .strip_prefix("GET /callback?")
        .and_then(|s| s.split_once(' '));
    let url = target.and_then(|(query, _)| Url::parse(&format!("{REDIRECT}?{query}")).ok());
    let mut localhost = false;
    loop {
        line.clear();
        if reader.read_line(&mut line).await? == 0 {
            return Ok(None);
        }
        if line == "\r\n" {
            break;
        }
        if let Some((key, value)) = line.split_once(':')
            && key.eq_ignore_ascii_case("host")
        {
            localhost = value.trim().eq_ignore_ascii_case("localhost:47863");
        }
    }
    // Ignore unrelated requests (including browser probes) without consuming the PKCE grant.
    // PendingAuthorization::exchange validates the full callback, including state and issuer.
    let callback =
        url.filter(|u| localhost && u.query_pairs().any(|(k, v)| k == "state" && v == state));
    let (status, body) = if callback.is_some() {
        (
            "200 OK",
            "Return to your terminal to see the sign-in result. You can close this tab.",
        )
    } else {
        (
            "400 Bad Request",
            "This request does not match the current login.",
        )
    };
    let reply = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{body}"
    );
    let _ = stream.write_all(reply.as_bytes()).await;
    Ok(callback.map(String::from))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn unrelated_requests_do_not_consume_the_callback() -> Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let server = tokio::spawn(async move { wait(&listener, "expected").await });
        for (host, state, status) in [
            ("other.invalid", "expected", "400"),
            ("localhost:47863", "unrelated", "400"),
            ("localhost:47863", "expected", "200"),
        ] {
            let mut stream = TcpStream::connect(addr).await?;
            let request = format!(
                "GET /callback?code=test-code&state={state}&iss=https%3A%2F%2Fboat.dev HTTP/1.1\r\nHost: {host}\r\n\r\n"
            );
            stream.write_all(request.as_bytes()).await?;
            let mut reply = String::new();
            timeout(Duration::from_secs(3), stream.read_to_string(&mut reply)).await??;
            assert!(reply.starts_with(&format!("HTTP/1.1 {status}")));
            assert!(!reply.contains("test-code"));
        }
        assert_eq!(
            server.await??,
            format!("{REDIRECT}?code=test-code&state=expected&iss=https%3A%2F%2Fboat.dev")
        );
        Ok(())
    }
}
