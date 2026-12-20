//! A key shown once, in the answer that makes it, is never kept by a cache on the way.

use super::*;

#[tokio::test]
async fn a_new_key_or_reading_key_is_answered_with_no_store() {
    let (_, app) = setup().await;
    let viewer = login_as(&app, "viewer", "viewer-password").await;
    let bearer = format!("Bearer {viewer}");
    let signed = [("authorization", bearer.as_str())];
    for (uri, body) in [
        ("/api/v1/auth/keys", json!({ "name": "Dashboard" })),
        ("/api/v1/me/reading-keys", json!({ "name": "Kobo" })),
    ] {
        let (status, headers, made) = send_raw(&app, "POST", uri, &signed, Some(body)).await;
        assert_eq!(status, StatusCode::CREATED, "{uri}: {made}");
        assert_eq!(headers[header::CACHE_CONTROL], "no-store", "{uri}");
    }
}
