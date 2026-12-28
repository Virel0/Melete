//! A fake Deezer for tests.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde_json::{Value, json};

use crate::musicbrainz::testing::PARANOID_ISRC;

/// Each request, as "search artist <words>", "artist 1", "albums 1", "album 10" or "track 100".
pub type Log = Arc<Mutex<Vec<String>>>;

/// Radiohead; OK Computer and a single called the same; Paranoid Android and songs with no
/// fitting code.
pub const RADIOHEAD: i64 = 1;
/// A band of the name whose albums are others.
pub const OTHER_RADIOHEAD: i64 = 2;
pub const OK_COMPUTER: i64 = 10;
/// OK Computer's deluxe edition, told by its barcode only.
pub const OK_COMPUTER_DELUXE: i64 = 11;
/// An album MusicBrainz has by neither name nor barcode.
pub const UNKNOWN_ALBUM: i64 = 12;
pub const PARANOID_ANDROID: i64 = 100;
/// A song whose code MusicBrainz doesn't know.
pub const CREEP: i64 = 101;
/// A song with Paranoid Android's code, by mistake.
pub const WRONG_CODE: i64 = 102;

fn album(id: i64, title: &str, artist: &str, barcode: &str) -> Value {
    json!({"id": id, "title": title, "record_type": "album", "nb_tracks": 12,
        "upc": barcode, "artist": {"id": RADIOHEAD, "name": artist}})
}

fn song(id: i64, title: &str, isrc: &str) -> Value {
    json!({"id": id, "title": title, "duration": 383, "isrc": isrc,
        "artist": {"id": RADIOHEAD, "name": "Radiohead"}, "album": {"id": OK_COMPUTER, "title": "OK Computer"}})
}

fn one(path: &str) -> Option<Value> {
    let nothing_of = |id: i64| {
        json!({"data": [album(id * 10, "Something Else", "Radiohead", ""),
            album(id * 10 + 1, "Another Thing", "Radiohead", "")]})
    };
    Some(match path {
        "artist/1" => json!({"id": 1, "name": "Radiohead", "nb_fan": 4_123_456}),
        "artist/2" => json!({"id": 2, "name": "Radiohead", "nb_fan": 1}),
        "artist/1/albums" => json!({"data": [
            album(OK_COMPUTER, "OK Computer (Deluxe)", "Radiohead", ""),
            album(14, "Radiohead", "Radiohead", ""),
            {"id": 15, "title": null},
            album(16, "Kid A", "Radiohead", ""),
        ]}),
        "artist/2/albums" => nothing_of(2),
        "album/10" => album(OK_COMPUTER, "OK Computer", "Radiohead", "724385522925"),
        "album/11" => album(
            OK_COMPUTER_DELUXE,
            "OK Computer OKNOTOK",
            "Radiohead",
            "634904086824",
        ),
        "album/12" => album(UNKNOWN_ALBUM, "Nothing", "Nobody", "1"),
        "track/100" => song(PARANOID_ANDROID, "Paranoid Android", PARANOID_ISRC),
        "track/101" => song(CREEP, "Creep", "GBAYE9200070"),
        "track/102" => song(WRONG_CODE, "Lucky", PARANOID_ISRC),
        _ => return None,
    })
}

fn searched(kind: &str, words: &str) -> Response {
    if words.contains("broken") {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    if words.contains("quota") {
        return axum::Json(json!({"error": {"type": "Exception", "code": 4}})).into_response();
    }
    let data = match kind {
        "artist" => json!([one("artist/1"), one("artist/2")]),
        "album" => json!([
            one("album/10"),
            album(13, "OK Computer", "Radiohead", ""),
            one("album/11")
        ]),
        "track" => json!([
            one("track/101"),
            one("track/100"),
            song(103, "Creep", "GBAYE9200071")
        ]),
        _ => json!([]),
    };
    axum::Json(json!({ "data": data })).into_response()
}

/// A fake Deezer: a search finds the things above whatever the words, except "broken" (a 500)
/// and "quota" (an error in a 200, as Deezer gives them); an id it doesn't know gets Deezer's
/// "no data".
pub async fn start() -> (super::Client, Log) {
    let log: Log = Arc::default();
    let router = axum::Router::new()
        .route(
            "/search/{kind}",
            get(
                |State(log): State<Log>,
                 Path(kind): Path<String>,
                 Query(query): Query<HashMap<String, String>>| async move {
                    let words = query.get("q").cloned().unwrap_or_default();
                    log.lock().unwrap().push(format!("search {kind} {words}"));
                    searched(&kind, &words)
                },
            ),
        )
        .route(
            "/{*path}",
            get(
                |State(log): State<Log>, Path(path): Path<String>| async move {
                    log.lock().unwrap().push(path.clone());
                    let none = json!({"error": {"type": "DataException", "message": "no data", "code": 800}});
                    axum::Json(one(&path).unwrap_or(none))
                },
            ),
        )
        .with_state(log.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let client = super::Client::with_base(base, Duration::from_millis(1)).unwrap();
    (client, log)
}

/// What the fake was asked, from the start.
pub fn asked(log: &Log) -> Vec<String> {
    log.lock().unwrap().clone()
}
