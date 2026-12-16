use std::{
    env, fs,
    net::{IpAddr, SocketAddr},
    num::NonZeroU16,
    os::unix::{fs::DirBuilderExt, process::CommandExt},
    path::PathBuf,
    process::{Command, ExitCode, Stdio},
};

use anyhow::{Context, Result, bail, ensure};
use boat_sdk::{Client, access::models::SshKeyRequest};
use clap::Args;

#[derive(Args)]
pub struct Connection {
    /// SSH private key with a matching .pub file. Default: auto-create ~/.ssh/boatr.
    #[arg(short, long, env = "BOATR_IDENTITY")]
    identity: Option<PathBuf>,
    /// Seconds between OpenSSH probes when the server is silent.
    #[arg(long, env = "BOATR_ALIVE_INTERVAL", default_value = "5")]
    alive_interval: NonZeroU16,
    /// Number of unanswered probes before disconnecting.
    #[arg(long, env = "BOATR_ALIVE_COUNT", default_value = "3")]
    alive_count: NonZeroU16,
}

#[derive(Args)]
pub struct Ports {
    #[arg(long, required_unless_present = "reverse")]
    remote: Option<NonZeroU16>,
    #[arg(long)]
    local: Option<NonZeroU16>,
    #[arg(long, requires = "local")]
    reverse: bool,
    #[arg(long, default_value = "127.0.0.1")]
    bind: IpAddr,
}

impl Ports {
    pub fn apply(self, ssh: &mut Command) {
        let remote = self.remote.or(self.local).unwrap().get();
        let local = self.local.map_or(remote, NonZeroU16::get);
        let (flag, listen, target) = if self.reverse {
            ("-R", remote, local)
        } else {
            ("-L", local, remote)
        };
        let listen = SocketAddr::new(self.bind, listen);
        ssh.args(["-N", "-oExitOnForwardFailure=yes", flag])
            .arg(format!("{listen}:127.0.0.1:{target}"))
            .arg("boatr");
    }
}

fn native(program: &str) -> Command {
    let mut command = Command::new(program);
    command.env_remove("BOAT_API_KEY");
    command
}

fn default_identity() -> Result<PathBuf> {
    let dir =
        PathBuf::from(env::var_os("HOME").context("set HOME or provide --identity")?).join(".ssh");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    let key = dir.join("boatr");
    if !key.try_exists()? && !dir.join("boatr.pub").try_exists()? {
        let status = native("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-C", "boatr", "-f"])
            .arg(&key)
            .stdin(Stdio::null())
            .status()
            .context("run ssh-keygen")?;
        ensure!(status.success(), "could not create {}", key.display());
    }
    Ok(key)
}

fn endpoint(forwarded: Option<&str>, direct: Option<&str>) -> Result<(String, u16)> {
    if let Some(value) = forwarded {
        let (host, port) = value.rsplit_once(':').context("invalid SSH endpoint")?;
        let host = host.trim_start_matches('[').trim_end_matches(']');
        ensure!(
            host.parse::<IpAddr>().is_ok()
                || (!host.is_empty()
                    && host
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))),
            "invalid SSH host"
        );
        Ok((host.into(), port.parse::<NonZeroU16>()?.get()))
    } else {
        let ip = direct
            .context("no SSH address; is the sandbox running?")?
            .parse::<IpAddr>()?;
        Ok((ip.to_string(), 22))
    }
}

impl Connection {
    pub async fn prepare(self, client: &Client, id: &str, program: &str) -> Result<Command> {
        let identity = match self.identity {
            Some(path) => path,
            None => default_identity()?,
        };
        ensure!(
            identity.is_file(),
            "missing SSH identity {}",
            identity.display()
        );
        let public = identity.with_added_extension("pub");
        let key =
            fs::read_to_string(&public).with_context(|| format!("read {}", public.display()))?;
        let key = key.trim();
        ensure!(
            key.lines().count() == 1 && !key.contains("PRIVATE KEY"),
            "expected an OpenSSH public key"
        );
        let access = client
            .add_ssh_key(id, &SshKeyRequest { key: key.into() })
            .await?;
        ensure!(
            access.ok && access.success != Some(false),
            "Boat rejected the SSH key"
        );
        let (host, port) = endpoint(access.ssh_endpoint.as_deref(), access.machine_ip.as_deref())?;
        let user = access
            .ssh_user
            .context("Boat did not return an SSH username")?;
        ensure!(
            !user.is_empty()
                && user
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b)),
            "invalid SSH username"
        );

        // Supply the API-pinned key directly, without leaving a temporary file after exec.
        let host_key = access.host_key.context("Boat did not return a host key")?;
        let mut fields = host_key.split_ascii_whitespace();
        let kind = fields.next().context("missing host key type")?;
        let data = fields.next().context("missing host key data")?;
        ensure!(
            kind.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-@.".contains(&b))
                && data
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b)),
            "invalid SSH host key"
        );

        let mut cmd = native(program);
        cmd.args(["-F", "/dev/null", "-i"])
            .arg(identity)
            .args([
                "-oIdentitiesOnly=yes",
                "-oControlMaster=no",
                "-oControlPersist=no",
                "-oConnectTimeout=10",
                "-oTCPKeepAlive=yes",
                "-oStrictHostKeyChecking=yes",
                "-oHostKeyAlias=boatr",
                "-oGlobalKnownHostsFile=/dev/null",
                "-oUserKnownHostsFile=/dev/null",
            ])
            .arg(format!("-oKnownHostsCommand=/bin/echo boatr {kind} {data}"))
            .arg(format!("-oServerAliveInterval={}", self.alive_interval))
            .arg(format!("-oServerAliveCountMax={}", self.alive_count))
            .arg(format!("-oHostName={host}"))
            .arg(format!("-oPort={port}"))
            .arg(format!("-oUser={user}"));
        Ok(cmd)
    }

    pub async fn copy(
        self,
        client: &Client,
        source: String,
        destination: String,
        recursive: bool,
    ) -> Result<ExitCode> {
        let remote = |s: &str| s.find(':').filter(|&i| !s[..i].contains('/'));
        let (id, src, dst) = match (remote(&source), remote(&destination)) {
            (Some(i), None) => (&source[..i], format!("boatr{}", &source[i..]), destination),
            (None, Some(i)) => (
                &destination[..i],
                source,
                format!("boatr{}", &destination[i..]),
            ),
            _ => bail!("specify exactly one remote path as ID:PATH"),
        };
        ensure!(!id.is_empty(), "missing sandbox ID");
        let mut scp = self
            .prepare(client, &crate::context::resolve(id)?, "scp")
            .await?;
        if recursive {
            scp.arg("-r");
        }
        scp.arg("--").arg(src).arg(dst);
        replace(scp)
    }
}

pub fn replace(mut command: Command) -> Result<ExitCode> {
    Err(command.exec()).context("launch OpenSSH")
}
