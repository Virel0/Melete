//! A party's own history: where it got to in each file it watched together, and its "next up"
//! from there, read as each member's own are (`/me/continue`, `/me/next-up`) but from
//! `party_progress`.

use sqlx::SqlitePool;

use crate::access::Access;

/// A film or episode in a party's history or "next up", with its title.
#[derive(Debug, sqlx::FromRow)]
pub struct Entry {
    pub file_id: i64,
    /// "resume" for a file the party is partway through, "next" for the episode after the
    /// furthest one it watched of a series; "watched" or "started" in its history.
    pub kind: String,
    /// How far in the party got, in seconds; 0 once watched or not started.
    pub position_seconds: f64,
    pub duration_seconds: Option<f64>,
    /// When the party last watched it, or for "next" the series, in Unix seconds.
    pub at: i64,
    pub movie_id: Option<i64>,
    pub series_id: Option<i64>,
    pub season: Option<i64>,
    pub episode: Option<i64>,
    /// The film's or series' title.
    pub title: String,
    pub year: Option<i64>,
    pub episode_name: Option<String>,
    pub poster_path: Option<String>,
    pub still_path: Option<String>,
    pub backdrop_path: Option<String>,
}

/// The title's columns for the file `f` (with `p` its party progress, if any).
const TITLE_COLUMNS: &str = "f.movie_id, f.series_id, f.season, f.episode,
     COALESCE(tm.title, m.parsed_title, ts.name, s.parsed_title, f.rel_path) AS title,
     COALESCE(tm.year, m.parsed_year, ts.year, s.parsed_year) AS year,
     (SELECT te.name FROM episodes_in_order te WHERE te.series_tmdb_id = ts.tmdb_id
          AND te.season = f.season AND te.episode = f.episode) AS episode_name,
     COALESCE(m.local_poster_key, tm.poster_path, s.local_poster_key, ts.poster_path)
         AS poster_path,
     (SELECT te.still_path FROM episodes_in_order te WHERE te.series_tmdb_id = ts.tmdb_id
          AND te.season = f.season AND te.episode = f.episode) AS still_path,
     COALESCE(m.local_backdrop_key, tm.backdrop_path, s.local_backdrop_key, ts.backdrop_path)
         AS backdrop_path";

const TITLE_JOINS: &str = "LEFT JOIN movies m ON m.id = f.movie_id
     LEFT JOIN tmdb_movies tm ON tm.tmdb_id = m.match_tmdb_id
     LEFT JOIN series s ON s.id = f.series_id
     LEFT JOIN tmdb_series ts ON ts.tmdb_id = s.match_tmdb_id";

/// What party `party_id` would watch next, of what `access` sees, most recent first: files it's
/// partway through, and for each series it has watched the first episode on disk after the
/// furthest it watched that it hasn't watched or started (with its "Skip filler" on, the first
/// that isn't filler). The first is where reopening the party picks up.
/// A file whose name gives another episode's title than the one it's numbered as is never
/// picked ([`crate::library::recognise::misnumbered`]): the episode's next file is, if it has
/// one.
pub async fn up_next(
    pool: &SqlitePool,
    party_id: i64,
    access: &Access,
    limit: i64,
) -> sqlx::Result<Vec<Entry>> {
    let mut skipped = skipped_files(pool, party_id).await?;
    for pass in 1.. {
        let entries = up_next_skipping(pool, (party_id, access), limit, &skipped).await?;
        let ids: Vec<i64> = entries.iter().map(|e| e.file_id).collect();
        let wrong =
            crate::library::recognise::misnumbered(&mut *pool.acquire().await?, &ids).await?;
        // Asked again a few times at most; any still found are left out.
        if wrong.is_empty() || pass == 4 {
            return Ok(entries
                .into_iter()
                .filter(|e| !wrong.contains(&e.file_id))
                .collect());
        }
        skipped.extend(wrong);
    }
    unreachable!("the passes end")
}

/// [`up_next`], passing over the files `skipped` names.
async fn up_next_skipping(
    pool: &SqlitePool,
    (party_id, access): (i64, &Access),
    limit: i64,
    skipped: &[i64],
) -> sqlx::Result<Vec<Entry>> {
    let sees = access.file_sql("f");
    let skipped = serde_json::to_string(skipped).expect("a list of numbers is JSON");
    // Episode numbers stay far below the multiplier, so season * it + episode orders episodes.
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "WITH furthest AS (
             SELECT f.series_id,
                 max(f.season * 1000000 + COALESCE(f.episode_end, f.episode)) AS mark,
                 max(p.updated_at) AS at
             FROM party_progress p JOIN media_files f ON f.id = p.file_id
             WHERE p.party_id = ?1 AND p.watched = 1 AND f.series_id IS NOT NULL
               AND f.season > 0 AND f.episode IS NOT NULL
             GROUP BY f.series_id
         ),
         following AS (
             SELECT f.id, w.at, COALESCE(p.position_seconds, 0) AS position,
                 row_number() OVER (PARTITION BY f.series_id
                                    ORDER BY f.season, f.episode, f.id) AS n
             FROM media_files f
             JOIN furthest w ON w.series_id = f.series_id
             LEFT JOIN party_progress p ON p.file_id = f.id AND p.party_id = ?1
             WHERE f.missing_since IS NULL AND f.season > 0 AND f.episode IS NOT NULL
               AND f.season * 1000000 + f.episode > w.mark
               AND COALESCE(p.watched, 0) = 0
               AND f.id NOT IN (SELECT value FROM json_each(?3))
               AND {sees}
         ),
         picks AS (
             SELECT id AS file_id, 'next' AS kind, at FROM following
             WHERE n = 1 AND position = 0
             UNION ALL
             SELECT p.file_id, 'resume', p.updated_at
             FROM party_progress p
             JOIN media_files f ON f.id = p.file_id
             WHERE p.party_id = ?1 AND p.position_seconds > 0 AND f.missing_since IS NULL
               AND {sees}
         )
         SELECT k.file_id, k.kind, COALESCE(p.position_seconds, 0.0) AS position_seconds,
             p.duration_seconds, k.at, {TITLE_COLUMNS}
         FROM picks k
         JOIN media_files f ON f.id = k.file_id
         {TITLE_JOINS}
         LEFT JOIN party_progress p ON p.party_id = ?1 AND p.file_id = k.file_id
         ORDER BY k.at DESC, k.file_id DESC
         LIMIT ?2"
    )))
    .bind(party_id)
    .bind(limit)
    .bind(skipped)
    .fetch_all(pool)
    .await
}

/// The files the party's "next up" passes over: none while its "Skip filler" is off, else the
/// filler files ([`crate::filler::files`]) of each series it has watched together. Only the
/// party's switch counts, never a member's own.
async fn skipped_files(pool: &SqlitePool, party_id: i64) -> sqlx::Result<Vec<i64>> {
    let series: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT DISTINCT s.id, s.match_tmdb_id
         FROM parties y
         JOIN party_progress p ON p.party_id = y.id
         JOIN media_files f ON f.id = p.file_id
         JOIN series s ON s.id = f.series_id
         WHERE y.id = ? AND y.skip_filler = 1 AND s.match_tmdb_id IS NOT NULL",
    )
    .bind(party_id)
    .fetch_all(pool)
    .await?;
    crate::filler::files(pool, &series).await
}

/// What party `party_id` has watched together, of what `access` sees, most recent first.
pub async fn watched(
    pool: &SqlitePool,
    party_id: i64,
    access: &Access,
    limit: i64,
) -> sqlx::Result<Vec<Entry>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT p.file_id, CASE WHEN p.watched = 1 THEN 'watched' ELSE 'started' END AS kind,
             p.position_seconds, p.duration_seconds, p.updated_at AS at, {TITLE_COLUMNS}
         FROM party_progress p
         JOIN media_files f ON f.id = p.file_id
         {TITLE_JOINS}
         WHERE p.party_id = ? AND f.missing_since IS NULL AND {}
         ORDER BY p.updated_at DESC, p.file_id DESC
         LIMIT ?",
        access.file_sql("f"),
    )))
    .bind(party_id)
    .bind(limit)
    .fetch_all(pool)
    .await
}

/// How far party `party_id` got in `file_id`, in seconds; None if it never played it together.
pub async fn position(pool: &SqlitePool, party_id: i64, file_id: i64) -> sqlx::Result<Option<f64>> {
    sqlx::query_scalar(
        "SELECT position_seconds FROM party_progress WHERE party_id = ? AND file_id = ?",
    )
    .bind(party_id)
    .bind(file_id)
    .fetch_optional(pool)
    .await
}

/// Notes where party `party_id` got to in `file_id`, as a member's report does for their own:
/// `at` seconds in while partway, or None once watched, which starts the next play over. A
/// length given is kept; one not given leaves the one known.
pub async fn record(
    pool: &SqlitePool,
    party_id: i64,
    file_id: i64,
    at: Option<f64>,
    duration_seconds: Option<f64>,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO party_progress (party_id, file_id, position_seconds, duration_seconds,
             watched, updated_at)
         VALUES (?1, ?2, COALESCE(?3, 0), ?4, ?3 IS NULL, ?5)
         ON CONFLICT (party_id, file_id) DO UPDATE SET
             position_seconds = excluded.position_seconds,
             duration_seconds = COALESCE(excluded.duration_seconds, duration_seconds),
             watched = MAX(watched, excluded.watched),
             updated_at = excluded.updated_at",
    )
    .bind(party_id)
    .bind(file_id)
    .bind(at)
    .bind(duration_seconds)
    .bind(crate::db::unix_now())
    .execute(pool)
    .await?;
    Ok(())
}
