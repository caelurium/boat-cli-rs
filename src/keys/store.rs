use anyhow::{Context, Result, ensure};
use boat_sdk::{
    Client, SecretString,
    customer_keys::{CustomerIdentity, KeyPin, SavedSetupScript},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, File},
    io::{ErrorKind, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::Arc,
};
use tempfile::NamedTempFile;

#[derive(Default, Serialize, Deserialize)]
struct State {
    pin: Option<KeyPin>,
    path: Option<PathBuf>,
    rotation: Option<Rotation>,
    activating: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct Rotation {
    pub old: PathBuf,
    pub new: PathBuf,
    pub old_recipient: String,
    pub new_recipient: String,
}

pub struct Store {
    pub dir: PathBuf,
    state: State,
    _lock: File,
}

fn directory(path: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)?;
    ensure!(path.symlink_metadata()?.is_dir(), "invalid key directory");
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

fn persist(path: &Path, replace: bool, write: impl FnOnce(&mut File) -> Result<()>) -> Result<()> {
    let parent = path.parent().context("missing parent directory")?;
    let mut tmp = NamedTempFile::new_in(parent)?;
    write(tmp.as_file_mut())?;
    tmp.as_file().sync_all()?;
    if replace {
        tmp.persist(path)?;
    } else {
        tmp.persist_noclobber(path)?;
    }
    File::open(parent)?.sync_all()?;
    Ok(())
}

pub fn generate(path: &Path) -> Result<CustomerIdentity> {
    let identity = CustomerIdentity::generate();
    persist(path, false, |f| {
        identity.with_secret(|s| {
            writeln!(f, "{s}")?;
            Ok(())
        })
    })
    .with_context(|| format!("save private key without overwriting {}", path.display()))?;
    Ok(identity)
}

pub fn read(path: &Path) -> Result<CustomerIdentity> {
    let meta = path
        .symlink_metadata()
        .with_context(|| format!("open key {}", path.display()))?;
    ensure!(
        meta.is_file() && meta.permissions().mode() & 0o077 == 0,
        "expected a private key file (chmod 600 {})",
        path.display()
    );
    let text = SecretString::new(fs::read_to_string(path)?);
    Ok(text.expose_secret().parse()?)
}

impl Store {
    pub async fn open(
        client: &Client,
        base: Option<&str>,
        org: Option<&str>,
        required: bool,
    ) -> Result<Option<Self>> {
        let root = crate::context::config_dir()?.join("keys");
        let base = reqwest::Url::parse(base.unwrap_or("https://boat.dev/api/v1"))?;
        let origin = root.join(format!(
            "{:x}",
            Sha256::digest(base.as_str().trim_end_matches('/'))
        ));
        if !required && !origin.try_exists()? {
            return Ok(None);
        }
        let user = client
            .me()
            .await?
            .user
            .id
            .filter(|s| !s.is_empty())
            .context("missing Boat account ID for key storage")?;
        let team = match org {
            None | Some("personal") => None,
            Some(name) => Some(crate::org::select(
                &client.list_organizations().await?.orgs,
                Some(name),
            )?),
        };
        let dir = origin.join(format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&(user, team))?)
        ));
        if !required && !dir.try_exists()? {
            return Ok(None);
        }
        directory(&dir)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(dir.join("lock"))?;
        lock.lock()?;
        let state = match fs::read(dir.join("state.json")) {
            Ok(data) => serde_json::from_slice(&data)?,
            Err(e) if e.kind() == ErrorKind::NotFound => State::default(),
            Err(e) => return Err(e.into()),
        };
        Ok(Some(Self {
            dir,
            state,
            _lock: lock,
        }))
    }

    fn save(&self) -> Result<()> {
        persist(&self.dir.join("state.json"), true, |f| {
            serde_json::to_writer(f, &self.state)?;
            Ok(())
        })
    }

    pub fn scripts(&self, scripts: &[SavedSetupScript]) -> Result<Option<PathBuf>> {
        if scripts.is_empty() {
            return Ok(None);
        }
        #[derive(Serialize)]
        struct Script<'a> {
            environment: &'a str,
            repository: &'a str,
            version: u64,
            contents: &'a SecretString,
        }
        let rows: Vec<_> = scripts
            .iter()
            .map(|s| Script {
                environment: &s.environment,
                repository: &s.repository,
                version: s.version,
                contents: &s.contents,
            })
            .collect();
        let mut tmp = tempfile::Builder::new()
            .prefix("setup-")
            .suffix(".json")
            .tempfile_in(&self.dir)?;
        serde_json::to_writer(&mut tmp, &rows)?;
        tmp.as_file().sync_all()?;
        let (_, path) = tmp.keep()?;
        File::open(&self.dir)?.sync_all()?;
        Ok(Some(path))
    }

    pub fn rotation(&self) -> Option<&Rotation> {
        self.state.rotation.as_ref()
    }
    pub fn start(&mut self, rotation: Rotation) -> Result<()> {
        self.state.rotation = Some(rotation);
        self.save()
    }
    pub fn activate(&mut self, pin: KeyPin, path: Option<PathBuf>) -> Result<()> {
        self.state = State {
            pin: Some(pin),
            path,
            rotation: None,
            activating: None,
        };
        self.save()
    }
    pub fn clear(&mut self) -> Result<()> {
        self.state = State::default();
        self.save()
    }
    pub fn check(&self, id: &CustomerIdentity) -> Result<()> {
        if let Some(recipient) = &self.state.activating {
            ensure!(
                recipient == &id.recipient(),
                "activation pending; retry key use with the original identity"
            );
        }
        if let Some(pin) = &self.state.pin {
            ensure!(
                pin.recipient == id.recipient(),
                "identity differs from the saved pin; verify the key and run key pin explicitly"
            );
        }
        Ok(())
    }
    // Persist the intent before registration: a lost HTTP response must not
    // cause the next command to submit unsealed data to an activated account.
    pub fn begin_activation(&mut self, path: &Path, id: &CustomerIdentity) -> Result<()> {
        self.state.path = Some(path.into());
        self.state.activating = Some(id.recipient());
        self.save()
    }
    pub fn path(&self, file: Option<&Path>) -> Result<Option<PathBuf>> {
        if let Some(path) = file {
            return Ok(Some(std::path::absolute(path)?));
        }
        if env::var_os("BOAT_PRIVATE_KEY").is_some() {
            return Ok(None);
        }
        Ok(self.state.path.clone())
    }
    pub fn identity(&self, file: Option<&Path>) -> Result<CustomerIdentity> {
        if let Some(path) = self.path(file)? {
            return read(&path);
        }
        let secret = SecretString::new(
            env::var("BOAT_PRIVATE_KEY").context("provide --key-file or BOAT_PRIVATE_KEY")?,
        );
        Ok(secret.expose_secret().parse()?)
    }
    pub async fn pinned(
        &self,
        client: &Client,
        file: Option<&Path>,
    ) -> Result<(Client, Arc<CustomerIdentity>)> {
        if self.state.activating.is_some() {
            anyhow::bail!(
                "activation pending; retry boatr key use {}",
                self.state
                    .path
                    .as_deref()
                    .context("missing activation path")?
                    .display()
            );
        }
        ensure!(
            self.rotation().is_none(),
            "rotation pending; rerun boatr key rotate"
        );
        let pin = self
            .state
            .pin
            .as_ref()
            .context("no trusted key for this account; run boatr key pin --key-file PATH")?;
        let identity = Arc::new(self.identity(file)?);
        let client = client
            .with_pinned_customer_key(identity.clone(), pin)
            .await?;
        Ok((client, identity))
    }
    pub fn active(&self) -> bool {
        self.state.pin.is_some() || self.rotation().is_some() || self.state.activating.is_some()
    }
}
