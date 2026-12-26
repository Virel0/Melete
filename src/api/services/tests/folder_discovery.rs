use super::*;
const URL: &str = "/api/v1/settings/seedbox-folders";

#[tokio::test]
async fn folder_discovery_uses_only_unsaved_pinned_sftp_and_connected_deluge() {
    let pool = db::open_in_memory().await;
    let admin = token(&pool, "admin", true).await;
    let viewer = token(&pool, "viewer", false).await;
    let app = routes(pool.clone(), rebuilds(true));
    let (url, fake) = crate::deluge::testing::start().await;
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("Completed")).unwrap();
    std::fs::write(root.path().join("Completed/private.mp4"), b"not listed").unwrap();
    let ssh = crate::seedbox::testing::start(root.path()).await;
    let deluge = json!({"values":{"MELETE_DOWNLOADS":"on","MELETE_DELUGE_URL":url,"MELETE_DELUGE_PASSWORD":"pw"}});
    let proposed = json!({"values":{"MELETE_SEEDBOX_HOST":"127.0.0.1","MELETE_SEEDBOX_USER":"user","MELETE_SEEDBOX_PASSWORD":"pw",
        "MELETE_SEEDBOX_HOST_KEY":ssh.fingerprint,"MELETE_SEEDBOX_PORT":ssh.port.to_string()}});
    let call = |key: String, body: Value| {
        let app = app.clone();
        async move { send(&app, "POST", URL, &key, Some(body)).await }
    };
    assert_eq!(
        call(viewer, proposed.clone()).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(admin.clone(), proposed.clone()).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        send(
            &app,
            "PUT",
            "/api/v1/settings/services/downloads",
            &admin,
            Some(deluge)
        )
        .await
        .0,
        StatusCode::OK
    );
    for unsafe_body in [
        json!({"values":{"MELETE_DELUGE_URL":"http://127.0.0.1/"}}),
        json!({"values":{"MELETE_SEEDBOX_HOST":"sftp://user:private@box.example"}}),
        json!({"values":{"MELETE_SEEDBOX_PORT":"65536"}}),
        json!({"values":{"MELETE_SEEDBOX_PATHS":"/anything=/"}}),
        json!({"values":{},"remove_agent":true}),
    ] {
        assert_eq!(
            call(admin.clone(), unsafe_body).await.0,
            StatusCode::BAD_REQUEST
        );
    }
    assert!(fake.lock().unwrap().calls.is_empty());
    assert_eq!(
        call(admin.clone(), proposed.clone()).await.0,
        StatusCode::BAD_GATEWAY
    );
    assert!(ssh.passwords.lock().unwrap().is_empty());
    {
        let mut f = fake.lock().unwrap();
        assert_eq!(
            f.calls,
            ["auth.login", "web.connected", "auth.delete_session"]
        );
        assert!(!f.connected && f.sessions.is_empty());
        f.calls.clear();
        f.connected = true;
    }
    let before = settings::stored(&pool).await.unwrap();
    let answer = app
        .clone()
        .oneshot(
            Request::post(URL)
                .header(header::AUTHORIZATION, format!("Bearer {admin}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(proposed.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(answer.status(), StatusCode::OK);
    assert_eq!(answer.headers()["cache-control"], "private, no-store");
    let body: Value =
        serde_json::from_slice(&answer.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(
        body,
        json!({"completed":"/home/user/Downloads/Completed=/Completed",
        "active":null,"separate":true,"ambiguous":false})
    );
    check_cleanup_suggestions(&app, &admin, &fake, proposed, body).await;
    assert_eq!(before, settings::stored(&pool).await.unwrap());
}

async fn check_cleanup_suggestions(
    app: &Router,
    admin: &str,
    fake: &crate::deluge::testing::Shared,
    mut request: Value,
    body: Value,
) {
    {
        let mut f = fake.lock().unwrap();
        assert_eq!(
            f.calls,
            [
                "auth.login",
                "web.connected",
                "core.get_config_values",
                "auth.delete_session"
            ]
        );
        assert!(f.connected && f.sessions.is_empty());

        f.calls.clear();
        f.torrents.insert(
            "1".repeat(40),
            json!({"name":"private","save_path":"/home/user/Downloads"}),
        );
    }
    let check = |body| send(app, "POST", URL, admin, Some(body));
    request["check_cleanup"] = json!(true);
    let verify = |state: &str| {
        let mut expected = body.clone();
        expected["cleanup"] = json!({"completed":state,"active":"unknown"});
        (StatusCode::OK, expected)
    };
    assert_eq!(check(request.clone()).await, verify("shared"));
    {
        let mut f = fake.lock().unwrap();
        assert_eq!(
            f.calls,
            [
                "auth.login",
                "web.connected",
                "core.get_config_values",
                "web.get_hosts",
                "core.get_torrents_status",
                "auth.delete_session"
            ]
        );
        assert!(f.connected && f.sessions.is_empty());
        assert_eq!(f.last_status_query, Some(json!([{}, ["save_path"]])));
        f.torrents.insert(
            "1".repeat(40),
            json!({"save_path":"/home/user/Downloads/Completed/private"}),
        );
    }
    assert_eq!(check(request.clone()).await, verify("no_overlap"));
    {
        let mut f = fake.lock().unwrap();
        f.hosts = Some(json!([]));
        f.calls.clear();
    }
    assert_eq!(check(request).await, verify("unknown"));

    let f = fake.lock().unwrap();
    assert!(f.connected && f.sessions.is_empty());
    assert!(!f.calls.iter().any(|c| c == "core.get_torrents_status"));
}
