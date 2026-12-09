//! Each title's TMDB keywords, for search by description: asked for once, one request a title
//! by the TMDB id already used, and kept as they are, since TMDB rarely changes them.

use super::*;

/// Titles filled in one run, so a large library is done over a few runs rather than all at
/// once.
const BATCH: i64 = 200;

/// Fetches the keywords of present titles that have none yet. Stops when TMDB refuses the token
/// or asks for a long pause; other failures skip a title until the next run. Returns how many
/// titles got theirs.
pub async fn refresh_keywords(pool: &SqlitePool, tmdb: &tmdb::Client) -> anyhow::Result<usize> {
    let mut done = 0;
    for (table, titles, tv) in [
        ("tmdb_movies", "movies", false),
        ("tmdb_series", "series", true),
    ] {
        let due: Vec<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT DISTINCT t.tmdb_id FROM {table} t JOIN {titles} x ON x.match_tmdb_id = t.tmdb_id
             WHERE x.missing_since IS NULL AND t.keywords IS NULL LIMIT ?"
        )))
        .bind(BATCH)
        .fetch_all(pool)
        .await?;
        for id in due {
            match tmdb.keywords(tv, id).await {
                Ok(found) => {
                    // A title TMDB no longer has keeps an empty list, so it isn't asked again.
                    let keywords = serde_json::to_string(&found.unwrap_or_default())?;
                    sqlx::query(sqlx::AssertSqlSafe(format!(
                        "UPDATE {table} SET keywords = ? WHERE tmdb_id = ?"
                    )))
                    .bind(keywords)
                    .bind(id)
                    .execute(pool)
                    .await?;
                    done += 1;
                }
                Err(err) => skip(
                    err,
                    "keywords",
                    &id.to_string(),
                    &mut RefreshReport::default(),
                )?,
            }
        }
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::tmdb::testing::{FakeTmdb, Reply};

    async fn keywords(pool: &SqlitePool, table: &str, id: i64) -> Option<String> {
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT keywords FROM {table} WHERE tmdb_id = ?"
        )))
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn present_titles_get_their_keywords_once_in_tmdbs_order() {
        let pool = crate::db::open_in_memory().await;
        sqlx::raw_sql(
            "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'm', 'movies', '/m'),
                 (2, 's', 'shows', '/s');
             INSERT INTO tmdb_movies (tmdb_id, title, fetched_at) VALUES (603, 'The Matrix', 1),
                 (604, 'Gone', 1), (605, 'Missing', 1);
             INSERT INTO tmdb_series (tmdb_id, name, fetched_at) VALUES (1399, 'Show', 1);
             INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation,
                 match_status, match_tmdb_id) VALUES (1, 1, 'M', 'M', 1, 'matched', 603),
                 (2, 1, 'G', 'G', 1, 'matched', 604);
             INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation,
                 match_status, match_tmdb_id, missing_since)
                 VALUES (3, 1, 'X', 'X', 1, 'matched', 605, 1);
             INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation,
                 match_status, match_tmdb_id) VALUES (1, 2, 'S', 'S', 1, 'matched', 1399);",
        )
        .execute(&pool)
        .await
        .unwrap();
        let fake = FakeTmdb::default();
        fake.reply(
            "/movie/603/keywords",
            vec![Reply::ok(json!({ "id": 603, "keywords": [
                { "id": 310, "name": "artificial intelligence" },
                { "id": 4565, "name": "dystopia" }] }))],
        );
        fake.reply(
            "/tv/1399/keywords",
            vec![Reply::ok(json!({ "id": 1399, "results": [
                { "id": 818, "name": "based on novel or book" },
                { "id": 1260, "name": "dragon" }] }))],
        );
        // 604 isn't on the fake: TMDB answers 404, as for a title it no longer has.
        let tmdb = fake.start().await;
        assert_eq!(refresh_keywords(&pool, &tmdb).await.unwrap(), 3);
        assert_eq!(
            keywords(&pool, "tmdb_movies", 603).await.as_deref(),
            Some(r#"["artificial intelligence","dystopia"]"#)
        );
        assert_eq!(
            keywords(&pool, "tmdb_series", 1399).await.as_deref(),
            Some(r#"["based on novel or book","dragon"]"#)
        );
        assert_eq!(
            keywords(&pool, "tmdb_movies", 604).await.as_deref(),
            Some("[]")
        );
        // A title no longer in the library isn't asked about.
        assert_eq!(keywords(&pool, "tmdb_movies", 605).await, None);
        // Each title is asked once.
        assert_eq!(refresh_keywords(&pool, &tmdb).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn a_failed_request_leaves_the_title_for_the_next_run() {
        let pool = crate::db::open_in_memory().await;
        sqlx::raw_sql(
            "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'm', 'movies', '/m');
             INSERT INTO tmdb_movies (tmdb_id, title, fetched_at) VALUES (603, 'The Matrix', 1);
             INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation,
                 match_status, match_tmdb_id) VALUES (1, 1, 'M', 'M', 1, 'matched', 603);",
        )
        .execute(&pool)
        .await
        .unwrap();
        let fake = FakeTmdb::default();
        fake.reply(
            "/movie/603/keywords",
            vec![
                Reply::status(axum::http::StatusCode::BAD_REQUEST),
                Reply::ok(json!({ "id": 603, "keywords": [{ "id": 4565, "name": "dystopia" }] })),
            ],
        );
        let tmdb = fake.start().await;
        assert_eq!(refresh_keywords(&pool, &tmdb).await.unwrap(), 0);
        assert_eq!(keywords(&pool, "tmdb_movies", 603).await, None);
        assert_eq!(refresh_keywords(&pool, &tmdb).await.unwrap(), 1);
        assert_eq!(
            keywords(&pool, "tmdb_movies", 603).await.as_deref(),
            Some(r#"["dystopia"]"#)
        );
    }
}
