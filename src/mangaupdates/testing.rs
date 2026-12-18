//! A fake MangaUpdates for tests.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Path, State};
use axum::routing::{get, post};

/// Each request, as "search <words>" or "series <id>", in order.
pub type Log = Arc<Mutex<Vec<String>>>;

/// A fake MangaUpdates: a search for "Berserk" finds the series (id 1) and a record with no
/// title; series 1 has 41 volumes, is ongoing, and has a coloured edition (id 2) beside a
/// spin-off; series 3 is complete in 2 volumes with no coloured edition; series 5 lists its
/// coloured edition (id 6) only as a spin-off, beside one that isn't coloured; any other is a
/// 404.
pub async fn start() -> (super::Client, Log) {
    let log: Log = Arc::default();
    let router = axum::Router::new()
        .route(
            "/series/search",
            post(
                |State(log): State<Log>, axum::Json(body): axum::Json<serde_json::Value>| async move {
                    let words = body["search"].as_str().unwrap_or_default().to_owned();
                    log.lock().unwrap().push(format!("search {words}"));
                    let results = match words.as_str() {
                        "Berserk" => serde_json::json!([
                            {"record": {"series_id": 1, "title": "Berserk", "type": "Manga",
                                        "year": "1989"}, "hit_title": "Berserk"},
                            {"record": {"series_id": 9, "title": " ", "type": "Manga"}},
                        ]),
                        _ => serde_json::json!([]),
                    };
                    axum::Json(serde_json::json!({"total_hits": 2, "results": results}))
                },
            ),
        )
        .route(
            "/series/{id}",
            get(|State(log): State<Log>, Path(id): Path<i64>| async move {
                log.lock().unwrap().push(format!("series {id}"));
                let body = match id {
                    1 => serde_json::json!({
                        "series_id": 1, "title": "Berserk",
                        "status": "41 Volumes (Ongoing)\n42 Volumes in another language",
                        "completed": false,
                        "related_series": [
                            {"relation_type": "Spin-Off", "related_series_id": 4,
                             "related_series_name": "Berserk Colored Prototype Spin-Off"},
                            {"relation_type": "Alternate Version", "related_series_id": 2,
                             "related_series_name": "Berserk (Colored)"},
                        ],
                    }),
                    5 => serde_json::json!({
                        "series_id": 5, "title": "Maken-Ki!", "status": "24 Volumes (Complete)",
                        "completed": true,
                        "related_series": [
                            {"relation_type": "Prequel", "related_series_id": 8,
                             "related_series_name": "Maken-Ki! Kai!! Colored"},
                            {"relation_type": "Spin-Off", "related_series_id": 10,
                             "related_series_name": "Maken-Ki! Side Stories"},
                            {"relation_type": "Spin-Off", "related_series_id": 6,
                             "related_series_name": "Maken-ki! - Full Color"},
                        ],
                    }),
                    3 => serde_json::json!({
                        "series_id": 3, "title": "Short One", "status": "2 Volumes (Complete)",
                        "completed": true, "related_series": [],
                    }),
                    _ => return Err(axum::http::StatusCode::NOT_FOUND),
                };
                Ok(axum::Json(body))
            }),
        )
        .with_state(log.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let client = super::Client::with_base(format!("http://{address}"), Duration::ZERO).unwrap();
    (client, log)
}
