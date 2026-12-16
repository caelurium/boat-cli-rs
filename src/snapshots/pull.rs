use std::{
    fs::{self, File},
    io::{Seek, Write},
    os::unix::fs::symlink,
    path::{Component, Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use boat_sdk::{Client, snapshots::SnapshotFile};
use serde_json::json;

fn relative(path: &Path) -> Result<&Path> {
    ensure!(
        path.components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir)),
        "unsafe snapshot path: {}",
        path.display()
    );
    Ok(path)
}

async fn stream(mut response: SnapshotFile, mut file: &File) -> Result<()> {
    while let Some(bytes) = response.next_chunk().await? {
        file.write_all(&bytes)?;
    }
    Ok(())
}

// Links are installed only after all downloads, so no extraction can follow one.
fn unpack(archive: File, root: &Path, links: &mut Vec<(PathBuf, PathBuf)>) -> Result<()> {
    let mut archive = tar::Archive::new(archive);
    for entry in archive.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        let dest = root.join(relative(&path)?);
        let kind = entry.header().entry_type();
        if kind.is_symlink() {
            let target = entry.link_name()?.context("missing symlink target")?;
            relative(&target)?;
            links.push((dest, target.into_owned()));
        } else {
            ensure!(
                kind.is_file() || kind.is_dir(),
                "unsupported snapshot entry: {}",
                path.display()
            );
            ensure!(
                entry.unpack_in(root)?,
                "invalid snapshot entry: {}",
                path.display()
            );
        }
    }
    Ok(())
}

pub(super) async fn restore(
    client: &Client,
    id: &str,
    out: Option<PathBuf>,
    paths: Vec<String>,
    json: bool,
) -> Result<()> {
    let out = match out {
        Some(path) => path,
        None => {
            ensure!(
                Path::new(id).file_name() == Some(id.as_ref()),
                "invalid snapshot ID"
            );
            PathBuf::from(id)
        }
    };
    ensure!(
        !out.try_exists()? && !out.is_symlink(),
        "destination already exists: {}",
        out.display()
    );
    let parent = out.parent().context("invalid destination")?;
    fs::create_dir_all(parent)?;
    let staging = tempfile::tempdir_in(parent)?;
    let mut links = Vec::new();
    let mut requests: Vec<_> = paths.iter().map(|p| Some(p.as_str())).collect();
    if requests.is_empty() {
        requests.push(None);
    }
    for path in requests {
        let local = relative(Path::new(path.unwrap_or("").trim_start_matches('/')))?;
        let response = client.snapshot_file(id, path, None).await?;
        ensure!(
            response.status() == reqwest::StatusCode::OK,
            "incomplete snapshot response"
        );
        let kind = response
            .headers()
            .get("x-snapshot-entry-kind")
            .and_then(|v| v.to_str().ok());
        match (kind, path) {
            (Some("file"), Some(_)) => {
                ensure!(
                    local.file_name().is_some(),
                    "missing filename for snapshot file"
                );
                let dest = staging.path().join(local);
                fs::create_dir_all(dest.parent().context("invalid file destination")?)?;
                stream(response, &File::create(dest)?).await?;
            }
            (Some("dir"), _) | (None, None) => {
                let mut archive = tempfile::tempfile_in(parent)?;
                stream(response, &archive).await?;
                archive.rewind()?;
                unpack(archive, staging.path(), &mut links)?;
            }
            _ => anyhow::bail!("unknown snapshot entry kind"),
        }
    }
    for (dest, target) in links {
        fs::create_dir_all(dest.parent().context("invalid link destination")?)?;
        symlink(target, dest)?;
    }
    fs::rename(staging.path(), &out).with_context(|| format!("restore to {}", out.display()))?;
    if json {
        println!("{}", json!({"snapshotId":id,"out":out}));
    } else {
        println!("Restored {id} to {}", out.display());
    }
    Ok(())
}
