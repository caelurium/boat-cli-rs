use std::{
    io::{self, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use boat_sdk::{
    Client,
    files::models::{FileFolderRequest, FileMoveRequest, FileUrlRequest},
};
use clap::Subcommand;
use reqwest::{RequestBuilder, Response, header::CONTENT_LENGTH, redirect::Policy};
use serde_json::json;
use tempfile::NamedTempFile;

#[derive(Subcommand)]
pub enum Files {
    /// List a directory (default: /home/user).
    Ls { id: String, path: Option<String> },
    /// Download to a local file, or use - for stdout.
    Get {
        id: String,
        remote: String,
        /// Defaults to the remote filename in the current directory.
        local: Option<PathBuf>,
    },
    /// Upload a local file, replacing the remote file.
    Put {
        id: String,
        local: PathBuf,
        remote: String,
    },
    /// Move or rename a file or directory.
    Mv {
        id: String,
        source: String,
        destination: String,
        #[arg(long)]
        overwrite: bool,
    },
    /// Create a directory and its parents.
    Mkdir { id: String, path: String },
    /// Remove a file, or a directory with -r.
    Rm {
        id: String,
        path: String,
        #[arg(short, long)]
        recursive: bool,
    },
}

impl Files {
    pub async fn run(self, client: &Client, json: bool) -> Result<()> {
        match self {
            Self::Ls { id, path } => {
                let listing = client.list_files(&id, path.as_deref()).await?;
                ensure!(
                    listing.ok && listing.success != Some(false),
                    "directory listing failed"
                );
                if json {
                    let entries: Vec<_> = listing.files.iter().map(|f| json!({
                        "name": f.name, "path": f.path, "size": f.size, "mode": f.mode,
                        "modifiedAt": f.modified_at, "isDir": f.is_dir, "isSymlink": f.is_symlink
                    })).collect();
                    println!(
                        "{}",
                        json!({"path":listing.path, "files":entries, "truncated":listing.truncated})
                    );
                } else {
                    for f in listing.files {
                        let suffix = if f.is_symlink {
                            "@"
                        } else if f.is_dir {
                            "/"
                        } else {
                            ""
                        };
                        println!(
                            "{}\t{}\t{}\t{}{suffix}",
                            f.mode, f.size, f.modified_at, f.name
                        );
                    }
                    if listing.truncated {
                        eprintln!("Boat truncated the directory listing.");
                    }
                }
            }
            Self::Mkdir { id, path } => {
                let result = client
                    .create_folder(&id, &FileFolderRequest { path, mode: None })
                    .await?;
                ensure!(
                    result.ok && result.success != Some(false),
                    "directory creation failed"
                );
                report(json, "Created", &result.path);
            }
            Self::Rm {
                id,
                path,
                recursive,
            } => {
                let result = client.delete_file(&id, &path, recursive).await?;
                ensure!(result.ok && result.success != Some(false), "removal failed");
                report(json, "Removed", &result.path);
            }
            Self::Mv {
                id,
                source,
                destination,
                overwrite,
            } => {
                let request = FileMoveRequest {
                    source,
                    destination,
                    overwrite: Some(overwrite),
                };
                let result = client.move_file(&id, &request).await?;
                ensure!(result.ok && result.success != Some(false), "move failed");
                report(json, "Moved to", &result.destination);
            }
            Self::Get { id, remote, local } => {
                let stdout = local.as_deref() == Some(Path::new("-"));
                let local = match local {
                    Some(path) => path,
                    None => Path::new(&remote)
                        .file_name()
                        .context("missing remote filename")?
                        .into(),
                };
                ensure!(!stdout || !json, "cannot combine --json with binary stdout");
                let request = FileUrlRequest {
                    path: remote,
                    ttl_seconds: None,
                };
                let signed = client.create_download_url(&id, &request).await?;
                ensure!(
                    signed.ok && signed.method == "GET",
                    "invalid download response"
                );
                let response = transfer(http()?.get(signed.url)).await?;
                ensure!(
                    response.status() == reqwest::StatusCode::OK,
                    "expected a complete download"
                );
                if stdout {
                    download(response, io::stdout().lock()).await?;
                } else {
                    // Keep the original destination intact until the entire transfer succeeds.
                    let mut temp =
                        NamedTempFile::new_in(local.parent().context("invalid local path")?)?;
                    let size = download(response, &mut temp).await?;
                    temp.persist(&local)
                        .with_context(|| format!("save {}", local.display()))?;
                    report_transfer(json, "Downloaded", &local, &signed.path, size);
                }
            }
            Self::Put { id, local, remote } => {
                let file = tokio::fs::File::open(&local)
                    .await
                    .with_context(|| format!("open {}", local.display()))?;
                let metadata = file.metadata().await?;
                ensure!(metadata.is_file(), "expected a regular file");
                let request = FileUrlRequest {
                    path: remote,
                    ttl_seconds: None,
                };
                let signed = client.create_upload_url(&id, &request).await?;
                ensure!(
                    signed.ok && signed.method == "PUT",
                    "invalid upload response"
                );
                transfer(
                    http()?
                        .put(signed.url)
                        .header(CONTENT_LENGTH, metadata.len())
                        .body(file),
                )
                .await?;
                report_transfer(json, "Uploaded", &local, &signed.path, metadata.len());
            }
        }
        Ok(())
    }
}

fn report(json: bool, action: &str, path: &str) {
    if json {
        println!("{}", json!({"path":path}));
    } else {
        println!("{action} {path}");
    }
}

fn report_transfer(json: bool, action: &str, local: &Path, remote: &str, size: u64) {
    if json {
        println!("{}", json!({"local":local,"remote":remote,"size":size}));
    } else {
        println!("{action} {remote} ({size} bytes)");
    }
}

// Signed URLs carry their own credentials. Never send the Boat token or print the URL.
fn http() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(30))
        .read_timeout(Duration::from_secs(60))
        .build()?)
}

async fn transfer(request: RequestBuilder) -> Result<Response> {
    let response = request.send().await.map_err(reqwest::Error::without_url)?;
    ensure!(
        response.status().is_success(),
        "file transfer failed: {}",
        response.status()
    );
    Ok(response)
}

async fn download(mut response: Response, mut output: impl Write) -> Result<u64> {
    let mut size = 0;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(reqwest::Error::without_url)?
    {
        output.write_all(&chunk)?;
        size += chunk.len() as u64;
    }
    output.flush()?;
    Ok(size)
}
