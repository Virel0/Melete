//! Fake Deezer and iTunes searches and their image servers, on one local address, answering by
//! the album title asked for.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::extract::{Query, RawQuery, State};
use axum::http::{StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

/// The cover the fake's image servers serve.
pub const JPEG: &[u8] = b"\xff\xd8\xff\xe0a cover found by name";

/// What the fake was asked: `deezer <q>`, `itunes <query string>` and `image <path>`.
pub type Log = Arc<Mutex<Vec<String>>>;

fn deezer_album(title: &str, artist: &str, cover: &str) -> Value {
    json!({"title": title, "artist": {"name": artist}, "cover_xl": cover, "cover_big": cover})
}

fn itunes_album(title: &str, artist: &str, artwork: &str) -> Value {
    json!({"collectionName": title, "artistName": artist, "artworkUrl100": artwork})
}

/// Deezer's answer for a search whose query names `q`.
fn deezer(q: &str) -> Response {
    let data = if q.contains("\"Mixtape One\"") {
        json!([
            deezer_album(
                "Mixtape One (Live)",
                "Portishead",
                "https://x.dzcdn.net/images/live.jpg"
            ),
            deezer_album(
                "Mixtape One",
                "Portishead",
                "https://cdn-images.dzcdn.net/images/one.jpg"
            ),
            deezer_album(
                "Mixtape One",
                "Portishead",
                "https://cdn-images.dzcdn.net/images/two.jpg"
            ),
        ])
    } else if q.contains("\"Near Miss\"") {
        json!([
            deezer_album(
                "Near Miss (Deluxe)",
                "Portishead",
                "https://x.dzcdn.net/images/a.jpg"
            ),
            deezer_album(
                "Near Miss",
                "Portishead Tribute",
                "https://x.dzcdn.net/images/b.jpg"
            ),
        ])
    } else if q.contains("\"Foreign\"") {
        json!([deezer_album(
            "Foreign",
            "Portishead",
            "https://evil.example/images/foreign.jpg"
        )])
    } else if q.contains("\"Broken\"") {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    } else if q.contains("\"Quota\"") {
        return axum::Json(json!({"error": {"type": "Exception", "code": 4}})).into_response();
    } else {
        json!([])
    };
    axum::Json(json!({ "data": data, "total": 0 })).into_response()
}

/// Apple's answer for a search for `term`.
fn itunes(term: &str) -> Response {
    let results = if term.ends_with("Tape Two") {
        json!([
            itunes_album(
                "Tape Two",
                "Someone Else",
                "https://is1-ssl.mzstatic.com/x/100x100bb.jpg"
            ),
            itunes_album(
                "Tape Two",
                "Portishead",
                "https://is1-ssl.mzstatic.com/image/thumb/two/100x100bb.jpg"
            ),
        ])
    } else if term.ends_with("Near Miss") {
        json!([itunes_album(
            "Near Misses",
            "Portishead",
            "https://is1-ssl.mzstatic.com/image/thumb/miss/100x100bb.jpg"
        )])
    } else if term.ends_with("Foreign") {
        json!([itunes_album(
            "Foreign",
            "Portishead",
            "http://is1-ssl.mzstatic.com/image/thumb/foreign/100x100bb.jpg"
        )])
    } else {
        json!([])
    };
    axum::Json(json!({ "resultCount": 0, "results": results })).into_response()
}

/// The fake, and a client that asks it (its image addresses still checked as the real
/// client's are, then fetched from the fake).
pub async fn start() -> (super::Client, Log) {
    let log: Log = Arc::default();
    let router = axum::Router::new()
        .route(
            "/search/album",
            axum::routing::get(
                |State(log): State<Log>, Query(query): Query<HashMap<String, String>>| async move {
                    let q = query.get("q").cloned().unwrap_or_default();
                    log.lock().unwrap().push(format!("deezer {q}"));
                    deezer(&q)
                },
            ),
        )
        .route(
            "/search",
            axum::routing::get(
                |State(log): State<Log>,
                 RawQuery(raw): RawQuery,
                 Query(query): Query<HashMap<String, String>>| async move {
                    log.lock()
                        .unwrap()
                        .push(format!("itunes {}", raw.unwrap_or_default()));
                    itunes(query.get("term").map_or("", String::as_str))
                },
            ),
        )
        .fallback(|State(log): State<Log>, uri: Uri| async move {
            log.lock().unwrap().push(format!("image {}", uri.path()));
            ([(header::CONTENT_TYPE, "image/jpeg")], JPEG)
        })
        .with_state(log.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let client = super::Client::with_bases(base.clone(), base.clone(), Some(base)).unwrap();
    (client, log)
}

/// What the fake was asked, from the start.
pub fn asked(log: &Log) -> Vec<String> {
    log.lock().unwrap().clone()
}
