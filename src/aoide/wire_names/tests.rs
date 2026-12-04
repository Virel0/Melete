use super::*;

#[test]
fn older_names_are_renamed_at_every_depth_and_nothing_else_changes() {
    let raw = r#"{"id":"i1","jellyfinId" : "7","n":12345678901234567890,"gain":1.10,"fieldUpdatedAt":{"jellyfinId":5,"position":6}}"#;
    assert_eq!(
        renamed(raw).as_deref(),
        Some(
            r#"{"id":"i1","trackId" : "7","n":12345678901234567890,"gain":1.10,"fieldUpdatedAt":{"trackId":5,"position":6}}"#
        )
    );
    assert_eq!(
        renamed(r#"{"id":"p","sourceJellyfinId":null,"name":"Mix"}"#).as_deref(),
        Some(r#"{"id":"p","sourcePlaylistId":null,"name":"Mix"}"#)
    );
    assert_eq!(
        renamed(r#"{"jellyfin_id":"8","source_jellyfin_id":"a","started_at":1}"#).as_deref(),
        Some(r#"{"track_id":"8","source_playlist_id":"a","started_at":1}"#)
    );
}

#[test]
fn a_value_or_a_quoted_name_inside_a_string_is_not_a_field() {
    let raw = r#"{"name":"jellyfinId","note":"\"jellyfinId\":\"x\"","jellyfinId":"7"}"#;
    assert_eq!(
        renamed(raw).as_deref(),
        Some(r#"{"name":"jellyfinId","note":"\"jellyfinId\":\"x\"","trackId":"7"}"#)
    );
}

#[test]
fn a_record_with_nothing_to_rename_or_that_would_hold_a_name_twice_is_left_alone() {
    assert_eq!(renamed(r#"{"trackId":"7","contentKey":"a|b|c|1"}"#), None);
    assert_eq!(renamed(r#"{"jellyfinId":"7","trackId":"7"}"#), None);
    assert_eq!(renamed(r#"{"jellyfinId":"7""#), None);
    assert_eq!(renamed("not json"), None);
}

/// Migration 0207 renames what the log held before push renamed it, as [`renamed`] would.
#[tokio::test]
async fn the_migration_renames_the_stored_records_as_push_does() {
    use sqlx::migrate::Migrator;
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .in_memory(true)
                .foreign_keys(true),
        )
        .await
        .unwrap();
    let all = sqlx::migrate!();
    let before = Migrator {
        migrations: all
            .migrations
            .iter()
            .filter(|m| m.version < 207)
            .cloned()
            .collect(),
        ..Migrator::DEFAULT
    };
    before.run(&pool).await.unwrap();
    let user = crate::auth::testing::user(&pool, "alice", false).await;
    let stored = [
        r#"{"id":"i1","playlistId":"p","jellyfinId":"7","n":12345678901234567890,"gain":1.10,"fieldUpdatedAt":{"jellyfinId":5}}"#,
        r#"{"id":"p","name":"\"jellyfinId\":","sourceJellyfinId":null}"#,
        r#"{"jellyfin_id":"8","started_at":1}"#,
        r#"{"jellyfinId":"7","trackId":"7"}"#,
        r#"{"trackId":"9","liked":true}"#,
    ];
    for (i, payload) in stored.iter().enumerate() {
        sqlx::query(
            "INSERT INTO aoide_ops (op_id, user_id, device_id, entity, entity_id, operation,
                 payload, created_at, received_at)
             VALUES (?, ?, 'phone', 'likes', ?, 'upsert', ?, 1, 1)",
        )
        .bind(format!("o{i}"))
        .bind(user.id)
        .bind(format!("e{i}"))
        .bind(payload)
        .execute(&pool)
        .await
        .unwrap();
    }
    all.run(&pool).await.unwrap();
    let now: Vec<String> = sqlx::query_scalar("SELECT payload FROM aoide_ops ORDER BY seq")
        .fetch_all(&pool)
        .await
        .unwrap();
    let expected: Vec<String> = stored
        .iter()
        .map(|raw| renamed(raw).unwrap_or_else(|| (*raw).to_owned()))
        .collect();
    assert_eq!(now, expected);
    assert_eq!(
        now[0],
        r#"{"id":"i1","playlistId":"p","trackId":"7","n":12345678901234567890,"gain":1.10,"fieldUpdatedAt":{"trackId":5}}"#
    );
    assert_eq!(
        now[3], stored[3],
        "a record holding both names is left alone"
    );
}
