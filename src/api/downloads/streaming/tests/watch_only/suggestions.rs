use super::*;

#[tokio::test]
async fn hints_only_use_local_accepted_public_matches_for_the_same_login_and_search() {
    let dir = tempfile::tempdir().unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, server, _, _) = setup(dir.path(), &pool).await;
    std::fs::create_dir_all(dir.path().join("Completed")).unwrap();
    let owner = auth::testing::user(&pool, "alice", true).await;
    let issue = || auth::issue_token(&pool, owner.id, auth::TokenKind::Session, "browser");
    let admin = issue().await.unwrap().1;
    let other = issue().await.unwrap().1;
    let hash = release(&pool, false).await;
    let donor = publish(&pool, 8, "copy.mp4", false).await;
    let setup = "INSERT INTO indexers(id,name,url,api_key,enabled,categories,movie_search_params,
            tv_search_params,source,added_at,tracker,proxy)
         SELECT id,'Feed' || id,download_url,'',1,'[]','[]','[]','melete',0,'public',0 FROM release_decisions;
         UPDATE release_decisions SET indexer_id=id,size=7;";
    sqlx::query(setup).execute(&pool).await.unwrap();
    sqlx::query("UPDATE release_decisions SET infohash=? WHERE id=8")
        .bind(&donor)
        .execute(&pool)
        .await
        .unwrap();
    let path = "/api/v1/streams?candidates=1";
    let list = |login: String, path: &'static str| {
        let app = app.clone();
        async move { json_response(request(&app, "GET", path, &login).await).await }
    };
    let hints = || list(admin.clone(), path);
    assert_eq!(hints().await["candidates"], json!([]));
    let t = json_response(request(&app, "POST", START, &admin).await).await;
    let logins = server.passwords.lock().unwrap().len();
    let result = hints().await;
    assert_eq!(result["candidates"], json!([8]));
    for secret in [hash.as_str(), donor.as_str(), "secret-link", "copy.mp4"] {
        assert!(!result.to_string().contains(secret));
    }
    assert_eq!(list(other, path).await["candidates"], json!([]));
    assert_eq!(
        list(admin.clone(), "/api/v1/streams?candidates=2").await["candidates"],
        json!([])
    );
    assert!(list(admin.clone(), LIST).await.get("candidates").is_none());
    for (change, restore) in [
        (
            "UPDATE indexers SET tracker='private' WHERE id=8",
            "UPDATE indexers SET tracker='public'",
        ),
        (
            "UPDATE release_decisions SET size=6",
            "UPDATE release_decisions SET size=7",
        ),
        (
            "UPDATE release_decisions SET size=70000",
            "UPDATE release_decisions SET size=7",
        ),
        (
            "UPDATE release_decisions SET accepted=0 WHERE id=8",
            "UPDATE release_decisions SET accepted=1",
        ),
        (
            "UPDATE release_decisions SET title='other' WHERE id=7",
            "UPDATE release_decisions SET title='Example'",
        ),
        (
            "UPDATE searches SET searched_at=1",
            "UPDATE searches SET searched_at=0",
        ),
    ] {
        sqlx::query(change).execute(&pool).await.unwrap();
        assert_eq!(hints().await["candidates"], json!([]), "{change}");
        sqlx::query(restore).execute(&pool).await.unwrap();
    }
    assert_eq!(hints().await["candidates"], json!([8]));
    assert_eq!(server.passwords.lock().unwrap().len(), logins);
    assert_eq!(fake.lock().unwrap().added_options.len(), 1);
    let close = format!("{LIST}/{}", t["id"].as_str().unwrap());
    assert_eq!(request(&app, "DELETE", &close, &admin).await.status(), 204);
    assert_eq!(hints().await["candidates"], json!([]));
}
