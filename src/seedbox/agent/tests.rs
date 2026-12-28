use super::*;

fn settings() -> config::Seedbox {
    config::Seedbox {
        host: "example.test".into(),
        port: 2200,
        user: "alice".into(),
        password: config::Secret::for_tests(""),
        host_key: "SHA256:example".into(),
        deluge_dir: "/home/alice/Completed".into(),
        sftp_dir: "/home/alice/Completed".into(),
    }
}

fn policy() -> serde_json::Value {
    serde_json::json!({
        "host": "example.test",
        "port": 2200,
        "user": "alice",
        "host_key": "SHA256:example",
        "folder": "/home/alice/Completed",
        "binary": "/opt/agent",
        "sha256": "a".repeat(64),
    })
}

#[test]
fn consent_cannot_move_between_accounts_keys_or_folders() {
    let mut seed = settings();
    assert!(Seedbox::new(seed.clone()).agent.is_none());
    assert!(approved(&seed, &policy().to_string()).is_some());
    for (key, value) in [
        ("host", "other.test"),
        ("host_key", "SHA256:other"),
        ("user", "bob"),
        ("folder", "/home/alice"),
        ("binary", "local"),
        ("sha256", "incorrect"),
        ("extra", "value"),
    ] {
        let mut data = policy();
        data[key] = value.into();
        assert!(approved(&seed, &data.to_string()).is_none());
    }
    seed.port += 1;
    assert!(approved(&seed, &policy().to_string()).is_none());
    seed.port -= 1;
    seed.sftp_dir = "/".into();
    assert!(approved(&seed, &policy().to_string()).is_none());
    for bad in [
        "/",
        "/home/../root",
        "/home//folder",
        "/home/./x",
        "/home/dir\nx",
    ] {
        seed.sftp_dir = bad.into();
        seed.deluge_dir = bad.into();
        let mut data = policy();
        data["folder"] = bad.into();
        assert!(approved(&seed, &data.to_string()).is_none());
    }
}

#[tokio::test]
async fn pin_exact_regular_binary_before_connecting() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("bin");
    let link = dir.path().join("link");
    let mut data = [0; 64];
    data[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    data[18] = 62;
    std::fs::write(&file, data).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    let digest: String = Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(
        artifact(&file, &digest).await.unwrap(),
        (data.to_vec(), "x86_64")
    );
    symlink(&file, &link).unwrap();
    assert!(artifact(&link, &digest).await.is_err());
    assert!(artifact(&file, &"0".repeat(64)).await.is_err());
    assert!(artifact(dir.path(), &digest).await.is_err());
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o620)).unwrap();
    assert!(artifact(&file, &digest).await.is_err());
}

#[tokio::test]
async fn no_binary_before_architecture_and_no_commit_before_validation() {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let target = approved(&settings(), &policy().to_string()).unwrap();
    for response in ["Rx86_64\nSVK", "Rx86_64\nK", "Rx86_64\nSX", "Raarch64\n"] {
        let (mut client, mut server) = tokio::io::duplex(512);
        server.write_all(response.as_bytes()).await.unwrap();
        server.shutdown().await.unwrap();
        let r = transfer(&mut client, &target, b"test", "x86_64").await;
        assert_eq!(r.is_ok(), response.ends_with('K'));
        drop(client);
        let mut input = BufReader::new(server);
        let mut line = String::new();
        input.read_line(&mut line).await.unwrap();
        if response.starts_with("Ra") {
            assert!(line.is_empty());
            continue;
        }
        assert_eq!(line, format!("{}\n", target.folder));
        line.clear();
        input.read_line(&mut line).await.unwrap();
        assert_eq!(line, format!("4 {}\n", target.sha256));
        line.clear();
        input.read_to_string(&mut line).await.unwrap();
        match response {
            "Rx86_64\nSVK" => assert_eq!(line, "testcommit\n"),
            "Rx86_64\nSX" => assert_eq!(line, "test"),
            _ => assert!(line.is_empty()),
        }
    }
}
