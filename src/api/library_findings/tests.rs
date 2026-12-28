use axum::body::Body;
use axum::extract::Request;
use axum::http::header;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::*;
use crate::auth::{self, TokenKind};

async fn token(pool: &SqlitePool, name: &str, admin: bool) -> String {
    let password = auth::generate_password().unwrap();
    let user = auth::create_user(pool, name, password, admin)
        .await
        .unwrap()
        .unwrap();
    auth::issue_token(pool, user.id, TokenKind::Session, "t")
        .await
        .unwrap()
        .1
}

async fn send(
    app: &Router,
    token: &str,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn an_admin_reads_the_report_and_dismisses_from_it() {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'films', 'movies', '/films');
         INSERT INTO library_findings (id, library_id, rel_path, kind, why, size, found_at) VALUES
             (1, 1, 'Film (2000)/disc.iso', 'unknown', 'disc.iso is a kind of file', 9, 5),
             (2, 1, 'Film (2000)/play.exe', 'runs', 'play.exe is a program', 7, 5);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let admin = token(&pool, "admin", true).await;
    let app = routes(pool.clone());
    let at = "/api/v1/admin/library-findings";
    let (status, body) = send(&app, &admin, "GET", at, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body[0],
        json!({
            "id": 2, "library": "films", "path": "Film (2000)/play.exe", "kind": "runs",
            "why": "play.exe is a program", "size": 7, "found_at": 5
        })
    );
    assert_eq!(body[1]["id"], 1);

    let dismiss = format!("{at}/dismiss");
    let all = json!({ "ids": [1, 2], "dismissed": true });
    let (status, body) = send(&app, &admin, "POST", &dismiss, Some(all)).await;
    assert_eq!((status, body), (StatusCode::OK, json!({ "changed": 2 })));
    let (_, body) = send(&app, &admin, "GET", at, None).await;
    assert_eq!(body, json!([]));
    let back = json!({ "ids": [2], "dismissed": false });
    let (_, body) = send(&app, &admin, "POST", &dismiss, Some(back)).await;
    assert_eq!(body, json!({ "changed": 1 }));
    let (_, body) = send(&app, &admin, "GET", &format!("{at}?dismissed=true"), None).await;
    assert_eq!(body[0]["id"], 1);

    let many = json!({ "ids": vec![1; AT_ONCE + 1], "dismissed": true });
    let (status, _) = send(&app, &admin, "POST", &dismiss, Some(many)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let user = token(&pool, "alice", false).await;
    let (status, _) = send(&app, &user, "GET", at, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn an_admin_moves_picked_files_to_the_trash() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();
    std::fs::write(dir.path().join("play.exe"), b"program").unwrap();
    std::fs::File::options()
        .write(true)
        .open(dir.path().join("play.exe"))
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(5))
        .unwrap();
    let pool = crate::db::open_in_memory().await;
    sqlx::query("INSERT INTO libraries (id, name, kind, path) VALUES (1, 'films', 'movies', ?)")
        .bind(root)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::raw_sql(
        "INSERT INTO library_findings
             (id, library_id, rel_path, kind, why, size, found_at, modified_at) VALUES
             (1, 1, 'play.exe', 'runs', 'play.exe is a program', 7, 5, 5),
             (2, 1, 'Gone (2001)', 'empty_folder', 'an empty folder', 0, 5, NULL);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let app = routes(pool.clone());
    let at = "/api/v1/admin/library-findings/trash";
    let both = json!({ "ids": [1, 2] });

    let user = token(&pool, "alice", false).await;
    let (status, _) = send(&app, &user, "POST", at, Some(both.clone())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(dir.path().join("play.exe").exists());

    let admin = token(&pool, "admin", true).await;
    let many = json!({ "ids": vec![1; MOVED_AT_ONCE + 1] });
    let (status, _) = send(&app, &admin, "POST", at, Some(many)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, body) = send(&app, &admin, "POST", at, Some(both)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        json!({ "moved": 1, "size": 7, "left": [{
            "id": 2, "path": "Gone (2001)", "why": "it's a folder; only files go to the trash"
        }] })
    );
    assert!(!dir.path().join("play.exe").exists());
}

#[tokio::test]
async fn an_admin_starts_and_stops_the_fuller_check() {
    let pool = crate::db::open_in_memory().await;
    let admin = token(&pool, "admin", true).await;
    let other = token(&pool, "alice", false).await;
    let app = routes(pool);
    let at = "/api/v1/admin/library-findings/full-check";
    for (method, body) in [("GET", None), ("POST", Some(json!({"run": true})))] {
        let (status, _) = send(&app, &other, method, at, body).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
    let (_, before) = send(&app, &admin, "GET", at, None).await;
    let expected = json!({
        "running": false, "waiting": false, "files": 0, "size": 0, "read": 0, "read_size": 0,
        "damaged": 0, "started_at": null, "finished_at": null,
    });
    assert_eq!(before, expected);
    let (status, on) = send(&app, &admin, "POST", at, Some(json!({"run": true}))).await;
    assert_eq!((status, &on["running"]), (StatusCode::OK, &json!(true)));
    assert!(on["started_at"].is_i64());
    let (_, off) = send(&app, &admin, "POST", at, Some(json!({"run": false}))).await;
    assert_eq!(off["running"], json!(false));
    let (status, _) = send(&app, &admin, "POST", at, Some(json!({"walk": 1}))).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}
