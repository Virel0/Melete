//! How a result stands here: in the library (as its viewer may see it), wanted, or asked for
//! already, by its TMDB or MusicBrainz id.

use super::*;

/// Narrows a music candidate's `in_library` to the libraries `access` lets the user see: an
/// album, song or artist only in a music library hidden from them isn't in the library for
/// them, as the rest of the API answers. Movies and series the user may not see are left out
/// whole by the caller.
pub async fn as_seen_by(
    pool: &SqlitePool,
    access: &Access,
    mut c: Candidate,
) -> anyhow::Result<Candidate> {
    if !c.in_library || !access.limits_libraries() {
        return Ok(c);
    }
    let (sql, id) = match c.kind.as_str() {
        "album" => (
            format!(
                "SELECT EXISTS (SELECT 1 FROM music_albums a WHERE a.mb_release_group_id = ?
                     AND a.missing_since IS NULL AND {})",
                access.album_sql("a")
            ),
            &c.mb_release_group_id,
        ),
        "song" => (
            format!(
                "SELECT EXISTS (SELECT 1 FROM music_tracks t WHERE t.mb_recording_id = ?
                     AND t.missing_since IS NULL AND {})",
                access.track_sql("t")
            ),
            &c.mb_recording_id,
        ),
        // Seen as the music API sees an artist: with an album, or a track crediting them, the
        // user may see.
        "artist" => (
            format!(
                "SELECT EXISTS (SELECT 1 FROM music_artists ar WHERE ar.mb_artist_id = ?
                     AND (EXISTS (SELECT 1 FROM music_albums a WHERE a.artist_id = ar.id
                             AND a.missing_since IS NULL AND {})
                          OR EXISTS (SELECT 1 FROM music_track_artists ta
                             JOIN music_tracks t ON t.id = ta.track_id
                             WHERE ta.artist_id = ar.id AND t.missing_since IS NULL AND {})))",
                access.album_sql("a"),
                access.track_sql("t")
            ),
            &c.mb_artist_id,
        ),
        _ => return Ok(c),
    };
    c.in_library = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_one(pool)
        .await?;
    // An album's cover is shown only where the album is.
    if !c.in_library && c.kind == "album" {
        c.poster = None;
    }
    Ok(c)
}

/// Says whether it's in the library, wanted, or asked for already.
pub(super) async fn mark(
    pool: &SqlitePool,
    user_id: i64,
    mut c: Candidate,
) -> anyhow::Result<Candidate> {
    let exists = |sql: &'static str, id: Option<String>| async move {
        sqlx::query_scalar::<_, bool>(sql)
            .bind(id)
            .fetch_one(pool)
            .await
    };
    match c.kind.as_str() {
        "movie" | "series" => {
            let table = if c.kind == "movie" {
                "movies"
            } else {
                "series"
            };
            let wanted = if c.kind == "movie" {
                "wanted_movies"
            } else {
                "wanted_series"
            };
            c.in_library = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT EXISTS (SELECT 1 FROM {table} WHERE missing_since IS NULL
                   AND (match_tmdb_id = ?1 OR arr_tmdb_id = ?1 OR tmdb_id = ?1))"
            )))
            .bind(c.tmdb_id)
            .fetch_one(pool)
            .await?;
            c.wanted = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT EXISTS (SELECT 1 FROM {wanted} WHERE tmdb_id = ? AND monitored = 1)"
            )))
            .bind(c.tmdb_id)
            .fetch_one(pool)
            .await?;
        }
        "artist" => {
            c.in_library = exists(
                "SELECT EXISTS (SELECT 1 FROM music_artists WHERE mb_artist_id = ?)",
                c.mb_artist_id.clone(),
            )
            .await?;
        }
        "album" => {
            c.in_library = exists(
                "SELECT EXISTS (SELECT 1 FROM music_albums
                                WHERE mb_release_group_id = ? AND missing_since IS NULL)",
                c.mb_release_group_id.clone(),
            )
            .await?;
        }
        _ => {
            c.in_library = exists(
                "SELECT EXISTS (SELECT 1 FROM music_tracks
                                WHERE mb_recording_id = ? AND missing_since IS NULL)",
                c.mb_recording_id.clone(),
            )
            .await?;
        }
    }
    if !matches!(c.kind.as_str(), "movie" | "series") {
        let asked = music_requests::Asked {
            kind: c.kind.clone(),
            title: c.title.clone(),
            artist: c.artist.clone(),
            mb_artist_id: c.mb_artist_id.clone(),
            mb_release_group_id: c.mb_release_group_id.clone(),
            mb_recording_id: c.mb_recording_id.clone(),
        };
        c.wanted = music_requests::wanted_already(pool, &asked)
            .await?
            .is_some();
    }
    c.poster = art::here(pool, &c).await?;
    c.requested = sqlx::query_scalar(
        "SELECT id FROM requests WHERE user_id = ? AND kind = ? AND state != 'declined'
           AND (tmdb_id = ? OR mb_recording_id = ? OR mb_release_group_id = ?
                OR (kind = 'artist' AND mb_artist_id = ?))
         ORDER BY id DESC LIMIT 1",
    )
    .bind(user_id)
    .bind(&c.kind)
    .bind(c.tmdb_id)
    .bind(&c.mb_recording_id)
    .bind(&c.mb_release_group_id)
    .bind(&c.mb_artist_id)
    .fetch_optional(pool)
    .await?;
    Ok(c)
}
