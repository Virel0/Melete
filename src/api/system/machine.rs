//! The computer Melete runs on, and how many videos it converts at once (admins only).

use std::sync::Arc;

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router, middleware};
use serde::Serialize;
use sqlx::SqlitePool;

use crate::api::auth::{AppState, require_admin};
use crate::machine;
use crate::transcode::{Hardware, Transcoder};

/// The route, for admins only.
pub fn routes(pool: SqlitePool, transcoder: Arc<Transcoder>) -> Router {
    let auth = AppState {
        pool,
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/admin/system/machine", get(about))
        .route_layer(middleware::from_fn_with_state(auth, require_admin))
        .with_state(transcoder)
}

#[derive(Serialize)]
struct About {
    /// Cores Melete may use.
    cores: usize,
    /// Memory it may use, in bytes; null when it can't be read.
    memory: Option<u64>,
    /// Videos converted at once at most.
    conversions: usize,
    /// Of those, how many on the processor.
    on_processor: usize,
    /// Whether the graphics card converts videos now.
    graphics_card: bool,
}

async fn about(State(transcoder): State<Arc<Transcoder>>) -> Json<About> {
    let machine = machine::here();
    let (conversions, on_processor) = transcoder.limits();
    Json(About {
        cores: machine.cores,
        memory: machine.memory,
        conversions,
        on_processor,
        graphics_card: transcoder.hardware() != Hardware::Software,
    })
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    use super::*;
    use crate::auth::{TokenKind, issue_token, testing};

    #[tokio::test]
    async fn admins_see_the_computer_and_what_it_converts_at_once() {
        let pool = crate::db::open_in_memory().await;
        let dir = tempfile::tempdir().unwrap();
        let transcoder = Transcoder::new("ffmpeg".into(), Hardware::Software, dir.path().into(), 4);
        transcoder.on_processor_at_most(2);
        let app = routes(pool.clone(), transcoder);
        for (name, admin) in [("alice", true), ("bob", false)] {
            let user = testing::user(&pool, name, admin).await;
            let (_, token) = issue_token(&pool, user.id, TokenKind::Session, "t")
                .await
                .unwrap();
            let request = Request::get("/api/v1/admin/system/machine")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            if !admin {
                assert_eq!(response.status(), StatusCode::FORBIDDEN);
                continue;
            }
            let body = response.into_body().collect().await.unwrap().to_bytes();
            let about: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert!(about["cores"].as_u64().unwrap() >= 1);
            assert!(about["memory"].as_u64().unwrap() > 1 << 20);
            assert_eq!(
                (
                    &about["conversions"],
                    &about["on_processor"],
                    &about["graphics_card"]
                ),
                (&4.into(), &2.into(), &false.into())
            );
        }
    }
}
