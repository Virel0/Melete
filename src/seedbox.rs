//! The seedbox over SFTP: the only code that talks to it. Its host key is pinned:
//! a server presenting any key but `MELETE_SEEDBOX_HOST_KEY` is dropped during the handshake,
//! before the password is sent. There's no trusting a key on first use; `host_key` shows what a
//! server presents so an admin can check it and pin it. Each connection notes the key exchange
//! it agreed on, and admin health warns while the latest one isn't post-quantum.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use russh::client;
use russh::keys::{HashAlg, PublicKeyOrCertificate};
use russh_sftp::client::SftpSession;
use serde::Serialize;

use crate::admin_health::{Finding, Level};
use crate::config;

pub(crate) mod folders;
#[cfg(all(feature = "pieria", target_os = "linux"))]
mod listening;
mod tidy;

/// Key exchanges that stay private even against a quantum computer later: traffic recorded
/// today can't be decrypted with one. Melete offers the first; OpenSSH 9.9 and later answers
/// with it.
const POST_QUANTUM: [&str; 3] = [
    "mlkem768x25519-sha256",
    "sntrup761x25519-sha512",
    "sntrup761x25519-sha512@openssh.com",
];

/// The key exchange the latest connection to the seedbox agreed on.
static AGREED: Mutex<Option<String>> = Mutex::new(None);

/// Notes the key exchange a connection to the download server agreed on, logging its name (and nothing
/// about the download server) when it changes.
fn agreed(name: &str) {
    let mut agreed = AGREED.lock().unwrap_or_else(PoisonError::into_inner);
    if agreed.as_deref() != Some(name) {
        if POST_QUANTUM.contains(&name) {
            tracing::info!(
                key_exchange = name,
                "the download server link is post-quantum"
            );
        } else {
            tracing::warn!(
                key_exchange = name,
                "the download server link isn't post-quantum"
            );
        }
        *agreed = Some(name.to_owned());
    }
}

/// What admin health says while the latest connection to the download server agreed on a key exchange
/// that isn't post-quantum: downloads still work, but what's copied could be decrypted later.
pub fn finding() -> Option<Finding> {
    let agreed = AGREED.lock().unwrap_or_else(PoisonError::into_inner);
    finding_for(agreed.as_deref())
}

fn finding_for(agreed: Option<&str>) -> Option<Finding> {
    let name = agreed.filter(|name| !POST_QUANTUM.contains(name))?;
    Some(Finding {
        level: Level::Problem,
        code: "seedbox_not_post_quantum",
        message: format!(
            "The download server's SSH agreed on the key exchange {name}, which isn't post-quantum: downloads work, but copies recorded on the way could be decrypted later by a quantum computer. A download server on OpenSSH 9.9 or later agrees on mlkem768x25519-sha256; ask your provider to update it."
        ),
        count: 0,
        id: None,
    })
}

/// How long connecting, the handshake and signing in may take. (A handshake cut off by it
/// leaves russh's own session task to end at its inactivity timeout; nothing was sent.)
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// How long the whole connection test may take.
const TEST_TIMEOUT: Duration = Duration::from_secs(120);

/// Why the download server couldn't be reached or read. None of them quotes the password.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// The server presented another key than the pinned one: possibly an impostor.
    HostKey { presented: String },
    /// The user name and password were refused.
    Rejected,
    /// No connection, or signing in didn't finish: a network error or a timeout.
    Unreachable(String),
    /// Signed in, but SFTP failed: no SFTP subsystem, or a folder can't be listed.
    Sftp(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::HostKey { presented } => write!(
                f,
                "the download server presented the host key {presented}, not the pinned one; nothing was sent. If the download server really changed its key, check the new one with your provider and update MELETE_SEEDBOX_HOST_KEY"
            ),
            Error::Rejected => {
                f.write_str("the download server refused the user name and password")
            }
            Error::Unreachable(why) => write!(f, "can't reach the download server: {why}"),
            Error::Sftp(why) => write!(f, "the download server's SFTP: {why}"),
        }
    }
}

impl std::error::Error for Error {}

/// A key's fingerprint as OpenSSH writes it ("SHA256:..."); certificates aren't accepted.
fn fingerprint(key: &PublicKeyOrCertificate) -> String {
    match key {
        PublicKeyOrCertificate::PublicKey { key, .. } => {
            key.fingerprint(HashAlg::Sha256).to_string()
        }
        PublicKeyOrCertificate::Certificate(_) => "a certificate".to_owned(),
    }
}

/// Accepts the server's key only when it's the pinned one, and notes what it presented and the
/// key exchange agreed on.
struct Pin {
    pinned: Option<String>,
    presented: Arc<Mutex<Option<String>>>,
    key_exchange: Arc<Mutex<Option<String>>>,
}

impl client::Handler for Pin {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let presented = fingerprint(key);
        let accepted = self.pinned.as_deref() == Some(presented.as_str());
        *self
            .presented
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(presented);
        Ok(accepted)
    }

    async fn kex_done(
        &mut self,
        _shared_secret: Option<&[u8]>,
        names: &russh::Names,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        *self
            .key_exchange
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(names.kex.as_ref().to_owned());
        Ok(())
    }
}

/// How much the seedbox may send before Melete has taken it in. One copy moves at most this
/// much per round trip, so russh's 2 MiB default held a copy to about 10 MB/s at 100 ms; at
/// 32 MiB it's ten times that.
const WINDOW: u32 = 32 * 1024 * 1024;
/// SFTP reads asked for at once, enough to keep the window full (OpenSSH answers at most
/// 255 KiB a read).
const READS_AHEAD: usize = (WINDOW as usize).div_ceil(255 * 1024);
/// SFTP reads asked for at once while playing a file: about 2 MiB a round trip, 160 Mbit/s at
/// 100 ms. One at a time would hold a film to 20 Mbit/s there.
const STREAM_READS: usize = 8;

fn ssh_config() -> Arc<client::Config> {
    let mut config = client::Config::default();
    config.inactivity_timeout = Some(Duration::from_secs(120));
    config.window_size = WINDOW;
    Arc::new(config)
}

/// The SFTP session's settings: [`READS_AHEAD`] reads at once.
fn sftp_config() -> russh_sftp::client::Config {
    russh_sftp::client::Config {
        max_concurrent_reads: READS_AHEAD,
        ..Default::default()
    }
}

/// An SSH connection to `host` and `port`, the way the seedbox's proxy switch says: direct, or
/// only ever through the proxy.
async fn open(host: &str, port: u16, pin: Pin) -> Result<client::Handle<Pin>, russh::Error> {
    let stream = crate::proxy::stream::connect(crate::proxy::Service::Seedbox, host, port).await?;
    client::connect_stream(ssh_config(), stream, pin).await
}

/// Connects without credentials and returns the key the server presents; the connection is
/// dropped right after.
pub async fn host_key(host: &str, port: u16) -> Result<String, Error> {
    let presented = Arc::new(Mutex::new(None));
    let pin = Pin {
        pinned: None,
        presented: presented.clone(),
        key_exchange: Arc::default(),
    };
    let connected = tokio::time::timeout(CONNECT_TIMEOUT, open(host, port, pin)).await;
    if let Some(key) = presented
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
    {
        return Ok(key);
    }
    Err(match connected {
        Err(_) => Error::Unreachable("timed out".into()),
        Ok(Err(err)) => Error::Unreachable(err.to_string()),
        Ok(Ok(_)) => Error::Unreachable("it presented no host key".into()),
    })
}

/// The download server as configured: its address, pinned host key, sign-in and folders. It
/// reads, and deletes only leftovers in Melete's own folder there ([`Connection::remove_unchanged`]).
pub struct Seedbox {
    /// Local observations shared by this server's import worker and admin list.
    #[cfg(all(feature = "pieria", target_os = "linux"))]
    pub(crate) listening: listening::Cues,
    settings: config::Seedbox,
}

/// A connection to the pinned server before any credentials are sent.
/// Keep it bound to the same settings and consume it at most once.
pub(crate) struct Handshake<'a> {
    seed: &'a Seedbox,
    handle: client::Handle<Pin>,
    #[cfg(test)]
    key_exchange: Option<String>,
}

/// A signed-in SFTP session.
pub struct Connection {
    /// The SFTP session, for reading the seedbox's files.
    pub sftp: SftpSession,
    /// The key exchange the connection agreed on, for tests (admin health reads the latest).
    #[cfg(test)]
    pub key_exchange: Option<String>,
    // Kept so the SSH connection outlives the SFTP session.
    _handle: client::Handle<Pin>,
}

/// What a connection test found.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct TestReport {
    /// The pinned host key it connected with, as OpenSSH writes it.
    pub host_key: String,
    /// The SFTP folder Deluge's finished torrents are in.
    pub folder: String,
    /// How many entries that folder holds.
    pub entries: usize,
    /// Whether the folders Deluge keeps completed downloads in are where MELETE_SEEDBOX_PATHS
    /// says, as SFTP sees them.
    pub completed: Vec<PathCheck>,
}

/// Whether one of Deluge's folders for completed downloads is where SFTP expects it.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct PathCheck {
    /// The folder as Deluge names it.
    pub deluge_path: String,
    /// None when it's outside Deluge's folder for finished torrents.
    pub sftp_path: Option<String>,
    /// Whether SFTP finds a folder at `sftp_path`; false when that is None.
    pub found: bool,
}

impl Seedbox {
    /// The seedbox with these settings; nothing connects until [`connect`](Self::connect).
    pub fn new(settings: config::Seedbox) -> Self {
        Self {
            #[cfg(all(feature = "pieria", target_os = "linux"))]
            listening: Default::default(),
            settings,
        }
    }

    /// Connects, checks the host key against the pinned one before anything is sent, signs in
    /// with the password, and opens an SFTP session.
    ///
    /// # Errors
    ///
    /// [`Error::HostKey`] when the server presents another key, [`Error::Rejected`] when the
    /// user name and password are refused, [`Error::Unreachable`] when connecting or signing in
    /// fails or takes over 30 seconds, and [`Error::Sftp`] when the SFTP session can't be opened.
    pub async fn connect(&self) -> Result<Connection, Error> {
        self.handshake().await?.sign_in(sftp_config()).await
    }

    pub(crate) async fn connect_stream(&self) -> Result<Connection, Error> {
        self.handshake().await?.stream().await
    }

    pub(crate) async fn handshake(&self) -> Result<Handshake<'_>, Error> {
        let presented = Arc::new(Mutex::new(None));
        let key_exchange = Arc::new(Mutex::new(None));
        let pin = Pin {
            pinned: Some(self.settings.host_key.clone()),
            presented: presented.clone(),
            key_exchange: key_exchange.clone(),
        };
        let connected = tokio::time::timeout(
            CONNECT_TIMEOUT,
            open(&self.settings.host, self.settings.port, pin),
        )
        .await;
        let handle = match connected {
            Err(_) => return Err(Error::Unreachable("timed out".into())),
            Ok(Ok(handle)) => handle,
            Ok(Err(err)) => {
                let presented = presented
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take();
                return Err(match presented {
                    Some(key) if key != self.settings.host_key => Error::HostKey { presented: key },
                    _ => Error::Unreachable(err.to_string()),
                });
            }
        };
        let key_exchange = key_exchange
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(name) = &key_exchange {
            agreed(name);
        }
        Ok(Handshake {
            seed: self,
            handle,
            #[cfg(test)]
            key_exchange,
        })
    }

    pub(crate) fn approved_folder(&self) -> &str {
        &self.settings.deluge_dir
    }

    /// Where a folder Deluge names (its save path) is as SFTP sees it; None outside Deluge's
    /// folder for finished torrents, which is all Melete may fetch from.
    pub fn sftp_path(&self, deluge_path: &str) -> Option<String> {
        let (deluge, sftp) = (&self.settings.deluge_dir, &self.settings.sftp_dir);
        crate::paths::moved(deluge_path, deluge, sftp)
    }

    /// Connects, signs in, lists the folder for finished torrents, and checks that the
    /// folders Deluge named for completed downloads are there; all within two minutes.
    pub async fn test(&self, deluge_paths: &[String]) -> Result<TestReport, Error> {
        tokio::time::timeout(TEST_TIMEOUT, self.test_untimed(deluge_paths))
            .await
            .map_err(|_| Error::Unreachable("the test took more than two minutes".into()))?
    }

    async fn test_untimed(&self, deluge_paths: &[String]) -> Result<TestReport, Error> {
        let connection = self.connect().await?;
        let folder = self.settings.sftp_dir.clone();
        let entries = connection
            .sftp
            .read_dir(&folder)
            .await
            .map_err(|err| Error::Sftp(format!("can't list {folder}: {err}")))?
            .count();
        let mut completed = Vec::new();
        for deluge_path in deluge_paths {
            let sftp_path = self.sftp_path(deluge_path);
            let found = match &sftp_path {
                Some(path) => connection
                    .sftp
                    .metadata(path)
                    .await
                    .is_ok_and(|m| m.is_dir()),
                None => false,
            };
            completed.push(PathCheck {
                deluge_path: deluge_path.clone(),
                sftp_path,
                found,
            });
        }
        Ok(TestReport {
            host_key: self.settings.host_key.clone(),
            folder,
            entries,
            completed,
        })
    }
}

fn packet_queue(block: u32, budget: usize) -> russh_sftp::client::Config {
    const DATA_HEADER: u32 = 4 + 1 + 4 + 4;
    russh_sftp::client::Config {
        max_packet_len: block + DATA_HEADER,
        max_concurrent_reads: budget / block as usize,
        ..Default::default()
    }
}

impl Handshake<'_> {
    /// A short range must not start a full transfer's read-ahead queue.
    pub(crate) async fn stream(self) -> Result<Connection, Error> {
        self.sign_in(russh_sftp::client::Config {
            max_concurrent_reads: STREAM_READS,
            ..Default::default()
        })
        .await
    }

    /// A long verified range benefits from more replies in flight. Bound the
    /// payload independently of the number of queued requests.
    pub(crate) async fn watch(self) -> Result<Connection, Error> {
        self.sign_in(packet_queue(128 * 1024, 4 * 1024 * 1024))
            .await
    }

    /// Direct playback needs its first 64 KiB promptly. A grouped conversion
    /// waits for a whole cut, so request two 128 KiB replies per full page.
    /// Both queues allow at most 1.5 MiB of pending payload.
    pub(crate) async fn preview(self, grouped: bool) -> Result<Connection, Error> {
        let block = if grouped { 128 * 1024 } else { 64 * 1024 };
        self.sign_in(packet_queue(block, 24 * 64 * 1024)).await
    }

    async fn sign_in(self, config: russh_sftp::client::Config) -> Result<Connection, Error> {
        let mut handle = self.handle;
        let settings = &self.seed.settings;
        let signed_in = tokio::time::timeout(
            CONNECT_TIMEOUT,
            handle.authenticate_password(settings.user.clone(), settings.password.expose()),
        )
        .await
        .map_err(|_| Error::Unreachable("signing in timed out".into()))?
        .map_err(|err| Error::Unreachable(err.to_string()))?;
        if !signed_in.success() {
            return Err(Error::Rejected);
        }
        let sftp_error = |err: russh::Error| Error::Sftp(err.to_string());
        let channel = handle.channel_open_session().await.map_err(sftp_error)?;
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(sftp_error)?;
        let sftp = SftpSession::new_with_config(channel.into_stream(), config)
            .await
            .map_err(|err| Error::Sftp(err.to_string()))?;
        Ok(Connection {
            sftp,
            #[cfg(test)]
            key_exchange: self.key_exchange,
            _handle: handle,
        })
    }
}

/// An SSH server with SFTP over a folder, for tests: user "user", password "pw" unless a test
/// chooses one, and an Ed25519 host key made from a fixed seed. It notes every password it's
/// offered.
#[cfg(test)]
pub mod testing {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex};

    use russh::keys::ssh_key::private::Ed25519Keypair;
    use russh::keys::{HashAlg, PrivateKey};
    use russh::server::{Auth, Msg, Server as _, Session};
    use russh::{Channel, ChannelId};
    use russh_sftp::protocol::{
        Attrs, Data, File, FileAttributes, Handle, Name, OpenFlags, Status, StatusCode,
    };

    pub struct Running {
        pub port: u16,
        pub first_read: Arc<AtomicU32>,
        pub delay_next_ms: Arc<AtomicU32>,
        pub fingerprint: String,
        /// Passwords offered, in order.
        pub passwords: Arc<Mutex<Vec<String>>>,
    }

    pub fn host_key(seed: u8) -> PrivateKey {
        PrivateKey::from(Ed25519Keypair::from_seed(&[seed; 32]))
    }

    pub async fn start(root: &Path) -> Running {
        start_at(root, "127.0.0.1:0").await
    }

    /// [`start`], listening at `bind` (e.g. "[::1]:0").
    pub async fn start_at(root: &Path, bind: &str) -> Running {
        serve(root, bind, russh::Preferred::default(), "pw").await
    }

    /// [`start`], accepting only the password `accepts`, e.g. one made at run time.
    pub async fn start_accepting(root: &Path, accepts: &str) -> Running {
        serve(root, "127.0.0.1:0", russh::Preferred::default(), accepts).await
    }

    /// [`start`] for a server that offers only a classical key exchange, as OpenSSH before 9.9
    /// does with Melete.
    pub async fn start_classical(root: &Path) -> Running {
        let preferred = russh::Preferred {
            kex: std::borrow::Cow::Borrowed(&[
                russh::kex::CURVE25519,
                russh::kex::EXTENSION_SUPPORT_AS_SERVER,
                russh::kex::EXTENSION_OPENSSH_STRICT_KEX_AS_SERVER,
            ]),
            ..Default::default()
        };
        serve(root, "127.0.0.1:0", preferred, "pw").await
    }

    async fn serve(root: &Path, bind: &str, preferred: russh::Preferred, accepts: &str) -> Running {
        let key = host_key(7);
        let fingerprint = key.public_key().fingerprint(HashAlg::Sha256).to_string();
        let mut config = russh::server::Config::default();
        config.keys = vec![key];
        config.auth_rejection_time = std::time::Duration::from_millis(10);
        config.auth_rejection_time_initial = Some(std::time::Duration::ZERO);
        config.preferred = preferred;
        let config = Arc::new(config);
        let passwords = Arc::new(Mutex::new(Vec::new()));
        let first_read = Arc::new(AtomicU32::new(0));
        let delay_next_ms = Arc::new(AtomicU32::new(0));
        let mut server = Server {
            delay_next_ms: delay_next_ms.clone(),
            first_read: first_read.clone(),
            root: root.to_path_buf(),
            accepts: accepts.to_owned(),
            passwords: passwords.clone(),
        };
        let listener = tokio::net::TcpListener::bind(bind).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move { server.run_on_socket(config, &listener).await });
        Running {
            delay_next_ms,
            first_read,
            port,
            fingerprint,
            passwords,
        }
    }

    #[derive(Clone)]
    struct Server {
        delay_next_ms: Arc<AtomicU32>,
        first_read: Arc<AtomicU32>,
        root: PathBuf,
        accepts: String,
        passwords: Arc<Mutex<Vec<String>>>,
    }

    impl russh::server::Server for Server {
        type Handler = Connection;

        fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Connection {
            Connection {
                server: self.clone(),
                channels: HashMap::new(),
            }
        }
    }

    struct Connection {
        server: Server,
        channels: HashMap<ChannelId, Channel<Msg>>,
    }

    impl russh::server::Handler for Connection {
        type Error = russh::Error;

        async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
            self.server
                .passwords
                .lock()
                .unwrap()
                .push(password.to_owned());
            Ok(if user == "user" && password == self.server.accepts {
                Auth::Accept
            } else {
                Auth::Reject {
                    proceed_with_methods: None,
                    partial_success: false,
                }
            })
        }

        async fn channel_open_session(
            &mut self,
            channel: Channel<Msg>,
            reply: russh::server::ChannelOpenHandle,
            _session: &mut Session,
        ) -> Result<(), Self::Error> {
            self.channels.insert(channel.id(), channel);
            reply.accept().await;
            Ok(())
        }

        async fn subsystem_request(
            &mut self,
            id: ChannelId,
            name: &str,
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            match (name, self.channels.remove(&id)) {
                ("sftp", Some(channel)) => {
                    session.channel_success(id)?;
                    let sftp = Sftp {
                        delay_next_ms: self.server.delay_next_ms.clone(),
                        first_read: Some(self.server.first_read.clone()),
                        root: self.server.root.clone(),
                        dirs: HashMap::new(),
                        files: HashMap::new(),
                        next: 0,
                    };
                    russh_sftp::server::run(channel.into_stream(), sftp).await;
                }
                _ => session.channel_failure(id)?,
            }
            Ok(())
        }
    }

    /// SFTP over a folder; paths are taken as relative to it, and ".." is refused.
    struct Sftp {
        delay_next_ms: Arc<AtomicU32>,
        first_read: Option<Arc<AtomicU32>>,
        root: PathBuf,
        /// Open directory handles: their path, and whether they were listed already.
        dirs: HashMap<String, (String, bool)>,
        /// Open files by handle.
        files: HashMap<String, PathBuf>,
        next: u64,
    }

    impl Sftp {
        fn local(&self, path: &str) -> Result<PathBuf, StatusCode> {
            if path.split('/').any(|part| part == "..") {
                return Err(StatusCode::PermissionDenied);
            }
            Ok(self.root.join(path.trim_start_matches('/')))
        }
    }

    impl russh_sftp::server::Handler for Sftp {
        type Error = StatusCode;

        fn unimplemented(&self) -> Self::Error {
            StatusCode::OpUnsupported
        }

        async fn realpath(&mut self, id: u32, path: String) -> Result<Name, Self::Error> {
            let path = if path == "." { "/".to_owned() } else { path };
            Ok(Name {
                id,
                files: vec![File::dummy(path)],
            })
        }

        async fn stat(&mut self, id: u32, path: String) -> Result<Attrs, Self::Error> {
            let metadata =
                std::fs::metadata(self.local(&path)?).map_err(|_| StatusCode::NoSuchFile)?;
            Ok(Attrs {
                id,
                attrs: FileAttributes::from(&metadata),
            })
        }

        /// Links are reported as links, with their real mode: FileAttributes::from calls
        /// anything that isn't a folder a regular file.
        async fn lstat(&mut self, id: u32, path: String) -> Result<Attrs, Self::Error> {
            use std::os::unix::fs::MetadataExt;
            let metadata = std::fs::symlink_metadata(self.local(&path)?)
                .map_err(|_| StatusCode::NoSuchFile)?;
            let mut attrs = FileAttributes::from(&metadata);
            attrs.permissions = Some(metadata.mode());
            Ok(Attrs { id, attrs })
        }

        async fn open(
            &mut self,
            id: u32,
            filename: String,
            _flags: OpenFlags,
            _attrs: FileAttributes,
        ) -> Result<Handle, Self::Error> {
            let path = self.local(&filename)?;
            if !path.is_file() {
                return Err(StatusCode::NoSuchFile);
            }
            self.next += 1;
            let handle = format!("file{}", self.next);
            self.files.insert(handle.clone(), path);
            Ok(Handle { id, handle })
        }

        async fn fstat(&mut self, id: u32, handle: String) -> Result<Attrs, Self::Error> {
            let path = self.files.get(&handle).ok_or(StatusCode::Failure)?;
            let metadata = std::fs::metadata(path).map_err(|_| StatusCode::NoSuchFile)?;
            Ok(Attrs {
                id,
                attrs: FileAttributes::from(&metadata),
            })
        }

        async fn read(
            &mut self,
            id: u32,
            handle: String,
            offset: u64,
            len: u32,
        ) -> Result<Data, Self::Error> {
            use std::io::{Read, Seek, SeekFrom};
            let ms = self.delay_next_ms.swap(0, Ordering::Relaxed);
            if ms > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(ms.into())).await;
            }
            if let Some(first) = self.first_read.take() {
                first.store(len, Ordering::Relaxed);
            }
            let path = self.files.get(&handle).ok_or(StatusCode::Failure)?;
            let mut file = std::fs::File::open(path).map_err(|_| StatusCode::Failure)?;
            file.seek(SeekFrom::Start(offset))
                .map_err(|_| StatusCode::Failure)?;
            let mut data = vec![0; len as usize];
            let read = file.read(&mut data).map_err(|_| StatusCode::Failure)?;
            if read == 0 {
                return Err(StatusCode::Eof);
            }
            data.truncate(read);
            Ok(Data { id, data })
        }

        async fn opendir(&mut self, id: u32, path: String) -> Result<Handle, Self::Error> {
            if !self.local(&path)?.is_dir() {
                return Err(StatusCode::NoSuchFile);
            }
            self.next += 1;
            let handle = format!("dir{}", self.next);
            self.dirs.insert(handle.clone(), (path, false));
            Ok(Handle { id, handle })
        }

        async fn readdir(&mut self, id: u32, handle: String) -> Result<Name, Self::Error> {
            let (path, listed) = self.dirs.get(&handle).cloned().ok_or(StatusCode::Failure)?;
            if listed {
                return Err(StatusCode::Eof);
            }
            self.dirs.insert(handle, (path.clone(), true));
            let mut files = Vec::new();
            for entry in
                std::fs::read_dir(self.local(&path)?).map_err(|_| StatusCode::NoSuchFile)?
            {
                let entry = entry.map_err(|_| StatusCode::Failure)?;
                let metadata = entry.metadata().map_err(|_| StatusCode::Failure)?;
                files.push(File::new(
                    entry.file_name().to_string_lossy(),
                    FileAttributes::from(&metadata),
                ));
            }
            if files.is_empty() {
                return Err(StatusCode::Eof);
            }
            Ok(Name { id, files })
        }

        /// Removes a file, or a link as itself.
        async fn remove(&mut self, id: u32, filename: String) -> Result<Status, Self::Error> {
            std::fs::remove_file(self.local(&filename)?).map_err(|_| StatusCode::Failure)?;
            Ok(ok(id))
        }

        /// Removes an empty folder.
        async fn rmdir(&mut self, id: u32, path: String) -> Result<Status, Self::Error> {
            std::fs::remove_dir(self.local(&path)?).map_err(|_| StatusCode::Failure)?;
            Ok(ok(id))
        }

        async fn close(&mut self, id: u32, handle: String) -> Result<Status, Self::Error> {
            self.dirs.remove(&handle);
            self.files.remove(&handle);
            Ok(ok(id))
        }
    }

    fn ok(id: u32) -> Status {
        Status {
            id,
            status_code: StatusCode::Ok,
            error_message: "Ok".into(),
            language_tag: "en-US".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Secret;

    fn settings(port: u16, host_key: &str, password: &str) -> config::Seedbox {
        config::Seedbox {
            host: "127.0.0.1".into(),
            port,
            user: "user".into(),
            password: Secret::for_tests(password),
            host_key: host_key.into(),
            deluge_dir: "/home/user/Completed".into(),
            sftp_dir: "/Completed".into(),
        }
    }

    #[test]
    fn maps_delugess_folders_to_sftp_and_nothing_outside() {
        let seedbox = Seedbox::new(settings(22, "SHA256:x", "pw"));
        let map = |path: &str| seedbox.sftp_path(path);
        assert_eq!(map("/home/user/Completed").as_deref(), Some("/Completed"));
        assert_eq!(map("/home/user/Completed/").as_deref(), Some("/Completed"));
        assert_eq!(
            map("/home/user/Completed/movies").as_deref(),
            Some("/Completed/movies")
        );
        assert_eq!(map("/home/user/CompletedOther"), None);
        assert_eq!(map("/home/user/Downloads"), None);
        assert_eq!(map("/home/user/Completed/../.ssh"), None);
        let mut root = settings(22, "SHA256:x", "pw");
        root.sftp_dir = "/".into();
        let at_root = Seedbox::new(root);
        assert_eq!(
            at_root.sftp_path("/home/user/Completed/a").as_deref(),
            Some("/a")
        );
        assert_eq!(
            at_root.sftp_path("/home/user/Completed").as_deref(),
            Some("/")
        );
    }

    #[test]
    fn copies_keep_enough_in_flight_for_a_far_seedbox() {
        // Reads ahead fill the window, which is what one copy moves per round trip.
        assert!(ssh_config().window_size >= 32 * 1024 * 1024);
        assert!(sftp_config().max_concurrent_reads as u64 * 255 * 1024 >= u64::from(WINDOW));
    }

    #[tokio::test]
    async fn the_pinned_handshake_does_not_sign_in_until_allowed() {
        let dir = tempfile::tempdir().unwrap();
        let password = crate::auth::testing::password();
        let server = testing::start_accepting(dir.path(), &password).await;
        let seed = Seedbox::new(settings(server.port, &server.fingerprint, &password));
        let pending = seed.handshake().await.unwrap();
        assert!(server.passwords.lock().unwrap().is_empty());
        drop(pending);
        let next = seed.handshake().await.unwrap();
        assert!(server.passwords.lock().unwrap().is_empty());
        let _open = next.stream().await.unwrap();
        assert_eq!(server.passwords.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn connects_only_to_the_pinned_key() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("Completed/Some.Movie")).unwrap();
        std::fs::write(root.path().join("Completed/Some.Movie/movie.mkv"), b"x").unwrap();
        let server = testing::start(root.path()).await;

        // Learning the key sends nothing.
        assert_eq!(
            host_key("127.0.0.1", server.port).await.unwrap(),
            server.fingerprint
        );
        assert!(server.passwords.lock().unwrap().is_empty());

        let pinned = Seedbox::new(settings(server.port, &server.fingerprint, "pw"));
        let report = pinned
            .test(&[
                "/home/user/Completed".into(),
                "/home/user/Completed/Gone".into(),
                "/elsewhere".into(),
            ])
            .await
            .unwrap();
        assert_eq!((report.folder.as_str(), report.entries), ("/Completed", 1));
        let found: Vec<(Option<&str>, bool)> = report
            .completed
            .iter()
            .map(|c| (c.sftp_path.as_deref(), c.found))
            .collect();
        assert_eq!(
            found,
            [
                (Some("/Completed"), true),
                (Some("/Completed/Gone"), false),
                (None, false)
            ]
        );

        // Another key: refused during the handshake, before the password goes anywhere.
        let before = server.passwords.lock().unwrap().len();
        let other = testing::host_key(8)
            .public_key()
            .fingerprint(HashAlg::Sha256)
            .to_string();
        let impostor_check = Seedbox::new(settings(server.port, &other, "pw"));
        let err = impostor_check.test(&[]).await.unwrap_err();
        assert_eq!(
            err,
            Error::HostKey {
                presented: server.fingerprint.clone()
            }
        );
        assert!(err.to_string().contains("nothing was sent"));
        assert_eq!(
            server.passwords.lock().unwrap().len(),
            before,
            "no password was offered"
        );

        let wrong = Seedbox::new(settings(server.port, &server.fingerprint, "nope"));
        let err = wrong.test(&[]).await.unwrap_err();
        assert_eq!(err, Error::Rejected);
        assert!(!err.to_string().contains("nope"));
    }

    #[tokio::test]
    async fn notes_the_key_exchange_and_warns_when_it_isnt_post_quantum() {
        let root = tempfile::tempdir().unwrap();
        let current = testing::start(root.path()).await;
        let seedbox = Seedbox::new(settings(current.port, &current.fingerprint, "pw"));
        let connection = seedbox.connect().await.unwrap();
        assert_eq!(
            connection.key_exchange.as_deref(),
            Some("mlkem768x25519-sha256")
        );
        assert_eq!(finding_for(connection.key_exchange.as_deref()), None);

        let old = testing::start_classical(root.path()).await;
        let seedbox = Seedbox::new(settings(old.port, &old.fingerprint, "pw"));
        let connection = seedbox.connect().await.unwrap();
        assert_eq!(
            connection.key_exchange.as_deref(),
            Some("curve25519-sha256")
        );
        let warning = finding_for(connection.key_exchange.as_deref()).unwrap();
        assert_eq!(
            (warning.level, warning.code),
            (Level::Problem, "seedbox_not_post_quantum")
        );
        assert!(warning.message.contains("curve25519-sha256"));
        assert!(warning.message.contains("OpenSSH 9.9"));
        assert!(
            !warning.message.contains("127.0.0.1") && !warning.message.contains("pw"),
            "{}",
            warning.message
        );
        // Nothing known yet: nothing to say.
        assert_eq!(finding_for(None), None);
    }

    #[tokio::test]
    async fn reports_an_unreachable_seedbox() {
        let gone = Seedbox::new(settings(9, "SHA256:x", "pw"));
        assert!(matches!(
            gone.test(&[]).await.unwrap_err(),
            Error::Unreachable(_)
        ));
        assert!(matches!(
            host_key("127.0.0.1", 9).await.unwrap_err(),
            Error::Unreachable(_)
        ));
    }
}
