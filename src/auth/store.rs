use std::{
    env,
    fs::{self, File, OpenOptions},
    io::ErrorKind,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, ensure};
use boat_sdk::{SecretString, oauth::Tokens};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

#[derive(Deserialize, Serialize)]
pub(super) struct Session {
    pub access_token: SecretString,
    pub refresh_token: SecretString,
    pub scopes: Vec<String>,
    expires_at: u64,
}

fn now() -> Result<u64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())
}

impl Session {
    pub fn new(tokens: Tokens) -> Result<Self> {
        Ok(Self {
            access_token: tokens.access_token,
            refresh_token: tokens.refresh_token,
            scopes: tokens.scopes,
            expires_at: now()?.saturating_add(tokens.expires_in),
        })
    }

    fn needs_refresh(&self) -> Result<bool> {
        Ok(self.expires_at <= now()? + 60)
    }
}

pub(super) struct Store {
    dir: PathBuf,
    _lock: File,
}

impl Store {
    pub fn lock() -> Result<Self> {
        let config = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
            .context("set HOME or XDG_CONFIG_HOME to store Boat credentials")?;
        Self::open(config.join("boatr"))
    }

    fn open(dir: PathBuf) -> Result<Self> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)?;
        ensure!(
            dir.symlink_metadata()?.is_dir(),
            "expected a private boatr configuration directory"
        );
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
        // Lock a stable inode: the session file itself is replaced on every refresh.
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(dir.join("session.lock"))?;
        lock.lock()?;
        Ok(Self { dir, _lock: lock })
    }

    pub fn load(&self) -> Result<Option<Session>> {
        let path = self.dir.join("session.json");
        match path.symlink_metadata() {
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err.into()),
            Ok(meta) => ensure!(
                meta.is_file() && meta.permissions().mode() & 0o077 == 0,
                "expected a private session file (mode 600) at {}",
                path.display()
            ),
        }
        let bytes = fs::read(path)?;
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| anyhow::anyhow!("invalid Boat session; run boatr login again"))
    }

    pub fn save(&self, session: &Session) -> Result<()> {
        let mut temp = NamedTempFile::new_in(&self.dir)?;
        serde_json::to_writer(&mut temp, session)?;
        temp.as_file().sync_all()?;
        temp.persist(self.dir.join("session.json"))?;
        File::open(&self.dir)?.sync_all()?;
        Ok(())
    }

    // Keep the lock from reading the current refresh token through saving its replacement.
    pub async fn current(
        &self,
        refresh: impl AsyncFnOnce(&SecretString) -> Result<Tokens>,
    ) -> Result<Session> {
        let session = self
            .load()?
            .context("run boatr login or set BOAT_API_KEY")?;
        if !session.needs_refresh()? {
            return Ok(session);
        }
        let rotated = Session::new(refresh(&session.refresh_token).await?)?;
        self.save(&rotated)?;
        Ok(rotated)
    }

    pub fn remove(&self) -> Result<()> {
        Ok(fs::remove_file(self.dir.join("session.json"))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rotation_replaces_both_tokens_under_the_same_lock() -> Result<()> {
        let config = tempfile::tempdir()?;
        let dir = config.path().join("boatr");
        let store = Store::open(dir.clone())?;
        store.save(&Session {
            access_token: SecretString::new("expired"),
            refresh_token: SecretString::new("first"),
            scopes: vec![],
            expires_at: 0,
        })?;
        let lock = File::open(dir.join("session.lock"))?;
        store
            .current(async |token| {
                assert!(matches!(lock.try_lock(), Err(fs::TryLockError::WouldBlock)));
                assert_eq!(token.expose_secret(), "first");
                Ok(Tokens {
                    access_token: SecretString::new("new"),
                    refresh_token: SecretString::new("second"),
                    scopes: vec!["ssh".to_owned()],
                    expires_in: 3600,
                })
            })
            .await?;
        drop(store);
        let store = Store::open(dir.clone())?;
        let session = store
            .current(async |_| panic!("should reuse the new grant"))
            .await?;
        assert_eq!(session.access_token.expose_secret(), "new");
        assert_eq!(session.refresh_token.expose_secret(), "second");
        assert_eq!(session.scopes, ["ssh"]);
        assert_eq!(
            fs::metadata(dir.join("session.json"))?.permissions().mode() & 0o777,
            0o600
        );
        store.remove()?;
        assert!(store.load()?.is_none());
        Ok(())
    }
}
