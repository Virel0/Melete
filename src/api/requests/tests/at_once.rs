use super::*;

#[tokio::test]
async fn an_admin_chooses_which_kinds_skip_approval() {
    let pool = db::open_in_memory().await;
    let admin = token(&pool, "admin", true).await;
    let alice = token(&pool, "alice", false).await;
    let app = routes(pool.clone(), None, Sources::default());
    let id: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = 'alice'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let uri = format!("/api/v1/requests/settings/users/{id}");
    let put = async |who: &str, body: Value| send(&app, "PUT", &uri, who, Some(body)).await.0;
    let chosen = async || {
        let (_, settings) = send(&app, "GET", "/api/v1/requests/settings", &admin, None).await;
        settings["users"][1].clone()
    };

    let kinds = json!({"approved_services": ["manga", "books"]});
    assert_eq!(put(&alice, kinds.clone()).await, StatusCode::FORBIDDEN);
    assert_eq!(put(&admin, kinds).await, StatusCode::NO_CONTENT);
    let now = chosen().await;
    assert_eq!(now["approved_services"], json!(["books", "manga"]));
    assert_eq!(now["requests_approved"], false);

    for wrong in [
        json!({}),
        json!({"approved_services": ["games"]}),
        json!({"approved_services": [], "requests_approved": true}),
    ] {
        assert_eq!(put(&admin, wrong).await, StatusCode::BAD_REQUEST);
    }
    assert_eq!(chosen().await, now, "a refused change changes nothing");

    let everything = json!({"requests_approved": true});
    assert_eq!(put(&admin, everything).await, StatusCode::NO_CONTENT);
    assert_eq!(
        chosen().await["approved_services"]
            .as_array()
            .unwrap()
            .len(),
        8
    );
}
