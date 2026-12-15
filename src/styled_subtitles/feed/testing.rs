//! A fake styled subtitles feed on this machine: searches and answers about releases as set up,
//! attachments by path, and a log of every request it gets. Never a real feed.

use std::collections::HashMap;
use std::io::Read;
use std::sync::{Arc, Mutex};

use axum::extract::{Query, State};
use axum::http::{StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use serde_json::Value;

/// What the fake was asked: `search <q>`, `release <id>` and `get <path>`.
pub type Log = Arc<Mutex<Vec<String>>>;

/// What the fake answers.
#[derive(Default, Clone)]
pub struct Setup {
    /// A search whose words contain the key is answered with its list; others with none.
    pub searches: Vec<(String, Value)>,
    /// Answers about releases, by id.
    pub releases: HashMap<u64, Value>,
    /// Attachments by path; one whose bytes start with `redirect:` sends there instead.
    pub files: HashMap<String, Vec<u8>>,
}

struct Shared {
    setup: Setup,
    log: Log,
}

/// The fake, running: its address and its log.
pub struct Fake {
    /// e.g. http://127.0.0.1:12345
    pub base: String,
    pub log: Log,
}

impl Fake {
    /// The feed's address at the fake.
    pub fn address(&self) -> String {
        format!("{}/json", self.base)
    }

    /// A client for the fake, that looks no name up.
    pub fn feed(&self) -> super::Feed {
        self.feed_looking_up(&[])
    }

    /// A client for the fake that finds `names` at their addresses, and no other name.
    pub fn feed_looking_up(&self, names: &[(&str, &str)]) -> super::Feed {
        let names: HashMap<String, std::net::IpAddr> = names
            .iter()
            .map(|(name, ip)| ((*name).to_owned(), ip.parse().unwrap()))
            .collect();
        super::Feed::local(
            &self.address(),
            Arc::new(move |name: String| {
                let found = names.get(&name).map(|ip| std::net::SocketAddr::new(*ip, 0));
                Box::pin(async move {
                    found
                        .map(|a| vec![a])
                        .ok_or_else(|| std::io::Error::other(format!("{name} isn't known here")))
                })
            }),
        )
    }

    /// What it was asked, from the start.
    pub fn asked(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
}

/// Starts a fake answering as `setup` says.
pub async fn start(setup: Setup) -> Fake {
    let log: Log = Arc::default();
    let shared = Arc::new(Shared {
        setup,
        log: log.clone(),
    });
    let router = axum::Router::new()
        .route("/json", axum::routing::get(json))
        .fallback(file)
        .with_state(shared);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    Fake { base, log }
}

async fn json(
    State(shared): State<Arc<Shared>>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let log = |line: String| shared.log.lock().unwrap().push(line);
    if query.get("show").map(String::as_str) == Some("torrent") {
        let id: u64 = query.get("id").and_then(|i| i.parse().ok()).unwrap_or(0);
        log(format!("release {id}"));
        return match shared.setup.releases.get(&id) {
            Some(answer) => axum::Json(answer.clone()).into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        };
    }
    let q = query.get("q").cloned().unwrap_or_default();
    log(format!("search {q}"));
    let found = shared
        .setup
        .searches
        .iter()
        .find(|(key, _)| q.contains(key.as_str()))
        .map_or(Value::Array(Vec::new()), |(_, list)| list.clone());
    axum::Json(found).into_response()
}

async fn file(State(shared): State<Arc<Shared>>, uri: Uri) -> Response {
    let path = uri.path().to_owned();
    shared.log.lock().unwrap().push(format!("get {path}"));
    match shared.setup.files.get(&path) {
        Some(bytes) => match bytes.strip_prefix(b"redirect:") {
            Some(to) => (
                StatusCode::FOUND,
                [(header::LOCATION, String::from_utf8(to.to_vec()).unwrap())],
            )
                .into_response(),
            None => bytes.clone().into_response(),
        },
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// `bytes`, xz-packed as the feed keeps attachments.
pub fn xz(bytes: &[u8]) -> Vec<u8> {
    let mut packed = Vec::new();
    liblzma::read::XzEncoder::new(bytes, 6)
        .read_to_end(&mut packed)
        .unwrap();
    packed
}
