//! Optional helper on the same pinned SSH account as SFTP. Installation requires
//! an operator's exact deployment target, approved local artifact and previews.
use super::{Connection, Seedbox, config};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    task::JoinHandle,
    time::timeout,
};

mod reader;
pub(crate) use reader::Reader;

type Stream = russh::ChannelStream<russh::client::Msg>;
const MAX_BINARY: u64 = 16 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Approval {
    host: String,
    port: u16,
    user: String,
    host_key: String,
    folder: String,
    binary: PathBuf,
    sha256: String,
}

pub(super) struct Plan {
    target: Approval,
    ready: AtomicBool,
}

fn safe(path: &str) -> bool {
    !path.contains('\\')
        && !path.chars().any(char::is_control)
        && path.len() <= 4096
        && path.split('/').all(|p| !matches!(p, "" | "." | ".."))
}

fn approved(settings: &config::Seedbox, json: &str) -> Option<Approval> {
    let target: Approval = serde_json::from_str(json).ok()?;
    let digest = &target.sha256;
    (target.host == settings.host
        && target.port == settings.port
        && target.user == settings.user
        && target.host_key.starts_with("SHA256:")
        && target.host_key == settings.host_key
        && target.folder == settings.deluge_dir
        && target.folder == settings.sftp_dir
        && safe(target.folder.strip_prefix('/')?)
        && target.binary.is_absolute()
        && digest.len() == 64
        && digest
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
    .then_some(target)
}

impl Connection {
    pub(crate) fn agent_ready(&self) -> bool {
        self.agent
            .as_ref()
            .is_some_and(|agent| agent.ready.load(Ordering::Acquire))
    }
}

impl Seedbox {
    /// Only the running download pipeline can opt in. Testing settings is read-only.
    pub(crate) fn pipeline(settings: &config::Downloads) -> Option<Self> {
        let mut seed = Self::new(settings.seedbox.clone()?);
        if settings.download_previews
            && let Ok(json) = std::env::var("MELETE_SEEDBOX_AGENT")
        {
            if let Some(target) = approved(&seed.settings, &json) {
                seed.agent = Some(Arc::new(Plan {
                    target,
                    ready: AtomicBool::new(false),
                }));
            } else {
                tracing::warn!("Seedbox agent approval does not match. Keeping SFTP");
            }
        }
        Some(seed)
    }

    /// Run with the service tasks so a replacement pipeline cancels stale deployment.
    pub(crate) fn install_agent(&self) -> Option<JoinHandle<()>> {
        let plan = self.agent.clone()?;
        let seed = Self::new(self.settings.clone());
        Some(tokio::spawn(async move {
            match timeout(Duration::from_secs(120), install(&seed, &plan.target)).await {
                Ok(Ok(())) => {
                    plan.ready.store(true, Ordering::Release);
                    tracing::info!("Seedbox preview agent ready");
                }
                _ => tracing::warn!("Seedbox preview agent unavailable. Keeping SFTP"),
            }
        }))
    }
}

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

async fn artifact(path: &Path, digest: &str) -> io::Result<(Vec<u8>, &'static str)> {
    use std::os::unix::fs::PermissionsExt;
    let file = tokio::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .await?;
    let meta = file.metadata().await?;
    if !meta.is_file()
        || meta.permissions().mode() & 0o022 != 0
        || !(64..=MAX_BINARY).contains(&meta.len())
    {
        return Err(invalid());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_BINARY + 1).read_to_end(&mut bytes).await?;
    if bytes.len() as u64 != meta.len() || !bytes.starts_with(b"\x7fELF\x02\x01\x01") {
        return Err(invalid());
    }
    let machine = match &bytes[18..20] {
        [62, 0] => "x86_64",
        [183, 0] => "aarch64",
        _ => return Err(invalid()),
    };
    let actual: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if actual != digest {
        return Err(invalid());
    }
    Ok((bytes, machine))
}

async fn channel(connection: &Connection, script: &'static str) -> io::Result<Stream> {
    let channel = connection
        ._handle
        .channel_open_session()
        .await
        .map_err(|_| invalid())?;
    // Only bundled scripts go into the SSH command. Paths and digests travel on stdin.
    let cmd = format!("exec sh -c '{}'", script.replace('\'', "'\\''"));
    channel.exec(true, cmd).await.map_err(|_| invalid())?;
    Ok(channel.into_stream())
}

async fn install(seed: &Seedbox, target: &Approval) -> io::Result<()> {
    let (bytes, machine) = artifact(&target.binary, &target.sha256).await?;
    let conn = seed.connect().await.map_err(|_| invalid())?;
    let home = conn.sftp.canonicalize(".").await.map_err(|_| invalid())?;
    if home == "/" || !target.folder.starts_with(&format!("{home}/")) {
        return Err(invalid());
    }
    let mut stream = channel(&conn, include_str!("agent/install.sh")).await?;
    transfer(&mut stream, target, &bytes, machine).await
}

async fn transfer(
    stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
    target: &Approval,
    bytes: &[u8],
    machine: &str,
) -> io::Result<()> {
    let expected = format!("R{machine}\n");
    let mut reply = vec![0; expected.len()];
    stream.read_exact(&mut reply).await?;
    if reply != expected.as_bytes() {
        return Err(invalid());
    }
    let header = format!("{}\n{} {}\n", target.folder, bytes.len(), target.sha256);
    stream.write_all(header.as_bytes()).await?;
    stream.flush().await?;
    match stream.read_u8().await? {
        b'K' => return Ok(()),
        b'S' => {}
        _ => return Err(invalid()),
    }
    stream.write_all(bytes).await?;
    stream.flush().await?;
    if stream.read_u8().await? != b'V' {
        return Err(invalid());
    }
    stream.write_all(b"commit\n").await?;
    stream.flush().await?;
    if stream.read_u8().await? != b'K' {
        return Err(invalid());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
