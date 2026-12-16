use std::{
    collections::HashSet,
    ffi::OsStr,
    io::Write,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{Context, Result, ensure};
use boat_sdk::Client;
use serde_json::json;
use walkdir::WalkDir;

use crate::ssh::Connection;

// Include parents for traversal, but never descend into ignored directories
// or through a symlink that replaced a tracked directory.
fn git_paths(root: &Path) -> Result<Option<HashSet<PathBuf>>> {
    for parent in root.ancestors() {
        if !parent.join(".git").try_exists()? {
            continue;
        }
        let output = Command::new("git")
            .current_dir(root)
            .env_remove("BOAT_API_KEY")
            .args([
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
                "--",
                ".",
            ])
            .output()
            .context("run git ls-files")?;
        ensure!(
            output.status.success(),
            "git ls-files failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
        let mut selected = HashSet::new();
        for name in output
            .stdout
            .split(|&byte| byte == 0)
            .filter(|name| !name.is_empty())
        {
            let path = Path::new(OsStr::from_bytes(name));
            selected.extend(path.ancestors().map(Path::to_path_buf));
        }
        return Ok(Some(selected));
    }
    Ok(None)
}

fn entries(root: &Path) -> Result<Vec<PathBuf>> {
    let selected = git_paths(root)?;
    let mut paths = Vec::new();
    let walker = WalkDir::new(root)
        .min_depth(1)
        .into_iter()
        .filter_entry(|entry| {
            entry.file_name() != ".git"
                && selected
                    .as_ref()
                    .is_none_or(|set| set.contains(entry.path().strip_prefix(root).unwrap()))
        });
    for entry in walker {
        let entry = entry?;
        let kind = entry.file_type();
        if kind.is_file() || kind.is_symlink() || (kind.is_dir() && selected.is_none()) {
            paths.push(entry.into_path());
        }
    }
    Ok(paths)
}

fn send(root: &Path, paths: &[PathBuf], output: impl Write) -> Result<()> {
    let mut archive = tar::Builder::new(output);
    archive.follow_symlinks(false);
    for path in paths {
        archive
            .append_path_with_name(path, path.strip_prefix(root)?)
            .with_context(|| format!("archive {}", path.display()))?;
    }
    archive.finish()?;
    Ok(())
}

pub async fn run(
    client: &Client,
    id: &str,
    dir: PathBuf,
    to: Option<String>,
    connection: Connection,
    json: bool,
) -> Result<()> {
    let (destination, entries) = upload(client, id, dir, to, connection).await?;
    if json {
        println!(
            "{}",
            json!({"id":id,"destination":destination,"entries":entries})
        );
    } else {
        println!("Pushed {entries} entries to {id}:{destination}");
    }
    Ok(())
}

pub async fn upload(
    client: &Client,
    id: &str,
    dir: PathBuf,
    to: Option<String>,
    connection: Connection,
) -> Result<(String, usize)> {
    let root = dir
        .canonicalize()
        .with_context(|| format!("open {}", dir.display()))?;
    ensure!(root.is_dir(), "expected a directory: {}", dir.display());
    let destination = match to {
        Some(path) => path,
        None => {
            let name = root
                .file_name()
                .and_then(OsStr::to_str)
                .context("specify a destination with --to")?;
            format!("/home/user/{name}")
        }
    };
    ensure!(!destination.is_empty(), "empty destination");
    let paths = entries(&root)?;
    let quoted = shell_words::quote(&destination);
    let mut ssh = connection.prepare(client, id, "ssh").await?;
    let mut child = ssh
        .args(["-T", "boatr"])
        .arg(format!("mkdir -p -- {quoted} && tar -xf - -C {quoted}"))
        .stdin(Stdio::piped())
        .spawn()
        .context("launch OpenSSH")?;
    let result = send(&root, &paths, child.stdin.take().unwrap());
    let status = child.wait().context("wait for OpenSSH")?;
    result.context("stream directory to sandbox")?;
    ensure!(status.success(), "remote extraction failed ({status})");
    Ok((destination, paths.len()))
}
