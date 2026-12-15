use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use sha2::{Digest, Sha256};

use super::queue::{Downloads, files_of, needed};
use super::*;
use crate::local_ai::catalogue::{MODELS, TEXT_ENCODER};

/// What the fake release was asked: each file's name, with the Range asked for.
type Log = Arc<Mutex<Vec<(String, Option<String>)>>>;

#[derive(Clone, Default)]
struct Fake {
    log: Log,
    /// The release's files, by name.
    files: Arc<HashMap<&'static str, Vec<u8>>>,
    /// Files whose first answer stops after so many bytes.
    cut: Arc<Mutex<HashMap<&'static str, usize>>>,
    /// Files that fail with a 500 so many times first.
    failing: Arc<Mutex<HashMap<&'static str, usize>>>,
    /// Where the fake is, for its redirects.
    port: u16,
}

/// A fake release with `files`: `/v0.1.0/<name>` serves each, with ranges, and so does
/// `/elsewhere/<name>`; `out.bin` redirects to `/elsewhere/` by another name for the same
/// server (`localhost`), and `hop.bin` by its address.
async fn release(files: &[(&'static str, Vec<u8>)]) -> Release {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let fake = Fake {
        files: Arc::new(files.iter().cloned().collect()),
        port,
        ..Fake::default()
    };
    let router = axum::Router::new()
        .route("/v0.1.0/{name}", axum::routing::get(serve))
        .route("/elsewhere/{name}", axum::routing::get(elsewhere))
        .with_state(fake.clone());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let source = Source::local(format!("http://127.0.0.1:{port}/v0.1.0"));
    let data = tempfile::tempdir().unwrap();
    Release { fake, source, data }
}

/// A fake release, and a data folder to download into.
struct Release {
    fake: Fake,
    source: Source,
    data: tempfile::TempDir,
}

impl Release {
    /// The models folder, inside the data folder; not made yet.
    fn folder(&self) -> PathBuf {
        self.data.path().join("models")
    }

    /// Downloads `file` into the models folder.
    async fn get(&self, file: &File) -> anyhow::Result<()> {
        let client = Client::new(self.source.clone()).unwrap();
        client.fetch(&self.folder(), file, |_| {}).await
    }

    /// What it was asked: each file's name, with the Range asked for.
    fn asked(&self) -> Vec<(String, Option<String>)> {
        self.fake.log.lock().unwrap().clone()
    }

    /// The names of the files it was asked for.
    fn names_asked(&self) -> Vec<String> {
        self.asked().into_iter().map(|(name, _)| name).collect()
    }
}

/// A request for `name`, with `range` when one was asked for.
fn req(name: &str, range: Option<&str>) -> (String, Option<String>) {
    (name.to_owned(), range.map(str::to_owned))
}

fn range_of(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::RANGE)
        .map(|v| v.to_str().unwrap().to_owned())
}

async fn elsewhere(
    State(fake): State<Fake>,
    UrlPath(name): UrlPath<String>,
    headers: HeaderMap,
) -> Response {
    let range = range_of(&headers);
    fake.log
        .lock()
        .unwrap()
        .push((format!("elsewhere/{name}"), range.clone()));
    answer(&fake, &name, range)
}

async fn serve(
    State(fake): State<Fake>,
    UrlPath(name): UrlPath<String>,
    headers: HeaderMap,
) -> Response {
    let range = range_of(&headers);
    fake.log.lock().unwrap().push((name.clone(), range.clone()));
    let moved = |to: String| (StatusCode::FOUND, [(header::LOCATION, to)]).into_response();
    match name.as_str() {
        "out.bin" => moved(format!("http://localhost:{}/elsewhere/out.bin", fake.port)),
        "hop.bin" => moved(format!("http://127.0.0.1:{}/elsewhere/hop.bin", fake.port)),
        _ => answer(&fake, &name, range),
    }
}

/// `name` from the fake's files, from where `range` asks.
fn answer(fake: &Fake, name: &str, range: Option<String>) -> Response {
    if let Some(left) = fake.failing.lock().unwrap().get_mut(name)
        && *left > 0
    {
        *left -= 1;
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    let Some(bytes) = fake.files.get(name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let from: usize = range
        .as_deref()
        .and_then(|r| r.strip_prefix("bytes="))
        .and_then(|r| r.strip_suffix('-'))
        .map_or(0, |r| r.parse().unwrap());
    let rest = bytes[from..].to_vec();
    let (status, total) = (
        if range.is_some() {
            StatusCode::PARTIAL_CONTENT
        } else {
            StatusCode::OK
        },
        bytes.len(),
    );
    let mut response = match fake.cut.lock().unwrap().remove(name) {
        // The connection drops after `at` bytes of an answer that promised them all.
        Some(at) => {
            use futures_util::StreamExt;
            let first: Result<Vec<u8>, std::io::Error> = Ok(rest[..at].to_vec());
            // A moment after the first bytes went out, so they reach the client first.
            let cut = futures_util::stream::once(async {
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                Err(std::io::Error::other("cut"))
            });
            let pieces = futures_util::stream::iter([first]).chain(cut);
            let mut r = Response::new(Body::from_stream(pieces));
            r.headers_mut()
                .insert(header::CONTENT_LENGTH, rest.len().into());
            r
        }
        None => Response::new(Body::from(rest)),
    };
    *response.status_mut() = status;
    if status == StatusCode::PARTIAL_CONTENT {
        let range = format!("bytes {from}-{}/{total}", total - 1);
        response
            .headers_mut()
            .insert(header::CONTENT_RANGE, range.parse().unwrap());
    }
    response
}

/// A catalogue entry for `bytes` named `name`.
fn listed(name: &'static str, bytes: &[u8]) -> File {
    let sha: String = Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    File {
        name,
        what: "A test file",
        sha256: Box::leak(sha.into_boxed_str()),
        bytes: bytes.len() as u64,
    }
}

/// `n` bytes that aren't all the same.
fn content(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 31 % 251) as u8).collect()
}

fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .map(|entries| {
            entries
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

#[tokio::test]
async fn a_file_is_downloaded_checked_and_moved_into_place() {
    let bytes = content(300_000);
    let r = release(&[("weights.bpk", bytes.clone())]).await;
    let mut seen = Vec::new();
    let client = Client::new(r.source.clone()).unwrap();
    client
        .fetch(&r.folder(), &listed("weights.bpk", &bytes), |n| {
            seen.push(n)
        })
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(r.folder().join("weights.bpk")).unwrap(),
        bytes
    );
    assert_eq!(
        names_in(&r.folder()),
        ["weights.bpk"],
        "no part file is left"
    );
    assert_eq!(r.asked(), [req("weights.bpk", None)]);
    assert_eq!(seen.last(), Some(&300_000));
}

#[tokio::test]
async fn an_interrupted_download_resumes_where_it_stopped() {
    let bytes = content(300_000);
    let r = release(&[("weights.bpk", bytes.clone())]).await;
    r.fake.cut.lock().unwrap().insert("weights.bpk", 100_000);
    r.get(&listed("weights.bpk", &bytes)).await.unwrap();
    assert_eq!(
        std::fs::read(r.folder().join("weights.bpk")).unwrap(),
        bytes
    );
    let resumed = req("weights.bpk", Some("bytes=100000-"));
    assert_eq!(r.asked(), [req("weights.bpk", None), resumed]);
}

#[tokio::test]
async fn a_part_left_by_an_earlier_run_is_resumed() {
    let bytes = content(50_000);
    let r = release(&[("weights.bpk", bytes.clone())]).await;
    std::fs::create_dir(r.folder()).unwrap();
    std::fs::write(r.folder().join(".weights.bpk.part"), &bytes[..20_000]).unwrap();
    r.get(&listed("weights.bpk", &bytes)).await.unwrap();
    assert_eq!(
        std::fs::read(r.folder().join("weights.bpk")).unwrap(),
        bytes
    );
    assert_eq!(r.asked(), [req("weights.bpk", Some("bytes=20000-"))]);
}

#[tokio::test]
async fn a_file_with_another_checksum_is_deleted_and_never_used() {
    let listed_bytes = content(10_000);
    let mut served = listed_bytes.clone();
    served[5_000] ^= 1;
    let r = release(&[("weights.bpk", served)]).await;
    let err = r
        .get(&listed("weights.bpk", &listed_bytes))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("the wrong SHA-256"), "{err}");
    assert!(
        names_in(&r.folder()).is_empty(),
        "{:?}",
        names_in(&r.folder())
    );
}

#[tokio::test]
async fn more_than_the_listed_size_is_refused_and_deleted() {
    let r = release(&[("weights.bpk", content(20_000))]).await;
    let err = r
        .get(&listed("weights.bpk", &content(10_000)))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("more of weights.bpk"), "{err}");
    assert!(names_in(&r.folder()).is_empty());
    assert_eq!(r.asked().len(), 1, "not tried again");
}

#[tokio::test]
async fn a_redirect_to_a_host_not_on_the_list_is_refused() {
    let bytes = content(1_000);
    let r = release(&[("out.bin", bytes.clone())]).await;
    let err = r.get(&listed("out.bin", &bytes)).await.unwrap_err();
    assert!(format!("{err:#}").contains("redirect"), "{err:#}");
    // Asked once, not again, and the host it pointed to (localhost) never.
    assert_eq!(r.asked(), [req("out.bin", None)]);
    assert!(names_in(&r.folder()).is_empty());
}

#[tokio::test]
async fn a_redirect_to_a_listed_host_is_followed() {
    let bytes = content(1_000);
    let r = release(&[("hop.bin", bytes.clone())]).await;
    r.get(&listed("hop.bin", &bytes)).await.unwrap();
    assert_eq!(r.names_asked(), ["hop.bin", "elsewhere/hop.bin"]);
    assert_eq!(std::fs::read(r.folder().join("hop.bin")).unwrap(), bytes);
}

#[test]
fn only_githubs_hosts_are_allowed_and_only_over_https() {
    let source = Source::default();
    let allows = |url: &str| source.allows(&Url::parse(url).unwrap());
    assert!(allows(
        "https://github.com/Virel0/Helicon/releases/download/v0.1.0/x"
    ));
    assert!(allows(
        "https://release-assets.githubusercontent.com/github-production-release-asset/1/2"
    ));
    assert!(allows(
        "https://objects.githubusercontent.com/github-production-release-asset-2e65be/1"
    ));
    assert!(!allows("http://github.com/x"));
    assert!(!allows("http://release-assets.githubusercontent.com/x"));
    assert!(!allows("https://evil.githubusercontent.com/x"));
    assert!(!allows("https://github.com.example.org/x"));
    assert!(!allows("https://example.org/github.com"));
    assert!(!allows("https://192.168.1.10/x"));
}

#[test]
fn files_come_from_helicons_release_for_this_version() {
    assert_eq!(HELICON_VERSION, "0.1.0");
    assert_eq!(
        Source::default().url(&TEXT_ENCODER.files[0]),
        "https://github.com/Virel0/Helicon/releases/download/v0.1.0/text-encoder-1.bpk"
    );
}

#[test]
fn every_listed_file_has_a_plain_name() {
    for file in MODELS.iter().flat_map(|m| m.files.iter()) {
        assert!(plain_name(file.name), "{}", file.name);
    }
    for name in ["", "../x", "a/b", ".hidden", "x\\y", "..", "a b", "%2e%2e"] {
        assert!(!plain_name(name), "{name}");
    }
}

#[tokio::test]
async fn a_name_that_isnt_plain_is_never_asked_for() {
    let r = release(&[]).await;
    for name in ["../escape.bin", "sub/dir.bin", ".hidden"] {
        let file = File {
            name,
            what: "",
            sha256: "",
            bytes: 1,
        };
        let err = r.get(&file).await.unwrap_err();
        assert!(err.to_string().contains("plain file name"), "{err}");
    }
    assert!(r.asked().is_empty());
    assert!(!r.folder().exists());
}

#[tokio::test]
async fn nothing_is_asked_for_without_room_for_it() {
    let r = release(&[]).await;
    let huge = File {
        name: "huge.bpk",
        what: "",
        sha256: "",
        bytes: u64::MAX / 4,
    };
    let err = r.get(&huge).await.unwrap_err();
    assert!(err.to_string().contains("not enough room"), "{err}");
    assert!(r.asked().is_empty());
}

#[tokio::test]
async fn the_models_folder_is_made_only_inside_a_data_folder_that_is_there() {
    let bytes = content(100);
    let r = release(&[("a.txt", bytes.clone())]).await;
    let client = Client::new(r.source.clone()).unwrap();
    let nowhere = r.data.path().join("gone").join("models");
    let got = client
        .fetch(&nowhere, &listed("a.txt", &bytes), |_| {})
        .await;
    assert!(got.is_err());
    assert!(!r.data.path().join("gone").exists());
    r.get(&listed("a.txt", &bytes)).await.unwrap();
    assert!(r.folder().join("a.txt").is_file());
}

#[tokio::test]
async fn a_file_missing_from_the_release_is_not_tried_again() {
    let r = release(&[]).await;
    let err = r.get(&listed("gone.bpk", b"x")).await.unwrap_err();
    assert!(
        err.to_string().contains("v0.1.0 has no file gone.bpk"),
        "{err}"
    );
    assert_eq!(r.asked().len(), 1);
}

#[tokio::test]
async fn a_server_error_is_tried_again() {
    let bytes = content(1_000);
    let r = release(&[("weights.bpk", bytes.clone())]).await;
    r.fake.failing.lock().unwrap().insert("weights.bpk", 2);
    r.get(&listed("weights.bpk", &bytes)).await.unwrap();
    assert_eq!(r.asked().len(), 3);
    assert!(r.folder().join("weights.bpk").is_file());
}

async fn set(pool: &SqlitePool, name: &str, value: &str) {
    sqlx::query("INSERT OR REPLACE INTO settings (name, value, updated_at) VALUES (?, ?, 0)")
        .bind(name)
        .bind(value)
        .execute(pool)
        .await
        .unwrap();
}

/// Waits until the downloads have nothing left to do.
async fn settled(downloads: &Downloads) -> super::queue::Status {
    for _ in 0..500 {
        let status = downloads.status();
        if status.current.is_none() && status.waiting.is_empty() {
            return status;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the downloads never finished: {:?}", downloads.status());
}

/// The queue for `r`'s release, with downloading turned on or not.
async fn queue(r: &Release, on: bool) -> (SqlitePool, Arc<Downloads>) {
    let pool = crate::db::open_in_memory().await;
    if on {
        set(&pool, SETTING, "on").await;
    }
    (pool, Arc::new(Downloads::with_source(r.source.clone())))
}

#[tokio::test]
async fn the_queue_downloads_one_file_after_another_and_skips_those_in_place() {
    let (one, two, three) = (content(2_000), content(3_000), content(4_000));
    let r = release(&[("one.bpk", one.clone()), ("two.bpk", two.clone())]).await;
    let (pool, downloads) = queue(&r, true).await;
    std::fs::create_dir(r.folder()).unwrap();
    std::fs::write(r.folder().join("three.bpk"), &three).unwrap();
    let files = [
        listed("one.bpk", &one),
        listed("three.bpk", &three),
        listed("two.bpk", &two),
    ];
    assert_eq!(downloads.start(pool, r.folder(), &files), 3);
    let status = settled(&downloads).await;
    assert_eq!(status.done, ["one.bpk", "three.bpk", "two.bpk"]);
    assert!(status.failed.is_empty());
    let why = "in order, and the file in place isn't asked for";
    assert_eq!(r.names_asked(), ["one.bpk", "two.bpk"], "{why}");
    assert_eq!(names_in(&r.folder()), ["one.bpk", "three.bpk", "two.bpk"]);
}

#[tokio::test]
async fn nothing_is_downloaded_while_the_setting_is_off() {
    let bytes = content(1_000);
    let r = release(&[("one.bpk", bytes.clone())]).await;
    let (pool, downloads) = queue(&r, false).await;
    downloads.start(pool, r.folder(), &[listed("one.bpk", &bytes)]);
    let status = settled(&downloads).await;
    assert!(status.done.is_empty() && status.failed.is_empty());
    assert!(r.asked().is_empty());
    assert!(!r.folder().exists());
}

#[tokio::test]
async fn a_failure_is_reported_and_asking_again_tries_again() {
    let file = listed("one.bpk", &content(1_000));
    let r = release(&[]).await;
    let (pool, downloads) = queue(&r, true).await;
    downloads.start(pool.clone(), r.folder(), &[file]);
    let status = settled(&downloads).await;
    assert_eq!(status.failed.len(), 1);
    assert_eq!(status.failed[0].name, "one.bpk");
    assert!(status.failed[0].error.contains("has no file one.bpk"));
    downloads.start(pool, r.folder(), &[file]);
    settled(&downloads).await;
    assert_eq!(r.asked().len(), 2);
}

#[tokio::test]
async fn what_the_features_turned_on_need() {
    let pool = crate::db::open_in_memory().await;
    let ids = |models: Vec<crate::local_ai::catalogue::Model>| -> Vec<&'static str> {
        models.iter().map(|m| m.id).collect()
    };
    assert!(
        needed(&pool).await.unwrap().is_empty(),
        "nothing while it's off"
    );
    set(&pool, "MELETE_LOCAL_AI", "on").await;
    assert_eq!(
        ids(needed(&pool).await.unwrap()),
        ["text-encoder-1", "mix-rules-1"]
    );
    set(&pool, "MELETE_AI_MIX_BY", "openrouter").await;
    set(&pool, "MELETE_LOCAL_AI_SUBTITLES", "small").await;
    set(&pool, "MELETE_LOCAL_AI_SOUND_SEARCH", "on").await;
    assert_eq!(
        ids(needed(&pool).await.unwrap()),
        [
            "text-encoder-1",
            "speech-to-text-tiny-1",
            "voice-activity-1",
            "sound-encoder-1",
            "description-encoder-1",
        ]
    );
    set(&pool, "MELETE_LOCAL_AI_TRANSLATION", "on").await;
    assert_eq!(needed(&pool).await.unwrap().len(), 15);
    // The licence text two models share is asked for once.
    let files = files_of(&needed(&pool).await.unwrap());
    let mut names: Vec<&str> = files.iter().map(|f| f.name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), files.len());
}
