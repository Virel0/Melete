use super::*;

#[tokio::test]
async fn listings_and_rejected_requests_stay_private() {
    let pool = db::open_in_memory().await;
    let admin = login(&pool, "alice", true).await;
    let viewer = login(&pool, "bob", false).await;
    let app = routes(pool, None, None);
    let stale = "/api/v1/watch/expired";

    for (path, key, expected) in [
        ("/api/v1/downloads", admin.as_str(), 200),
        (stale, "invalid", 401),
        (stale, viewer.as_str(), 403),
        (POST, admin.as_str(), 409),
    ] {
        let reply = call(&app, path, key, None).await;
        assert_eq!(reply.status(), expected, "{path}");
        let headers = reply.headers();
        assert_eq!(
            headers[header::CACHE_CONTROL],
            "private, no-store",
            "{path}"
        );
        assert_eq!(headers[header::REFERRER_POLICY], "no-referrer", "{path}");
    }
}
