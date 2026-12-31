//! Downloads that failed, wait for an admin, or that Deluge stopped with an error.

use super::*;

/// Downloads that failed, by the service of what they were for: a series' under Anime when the
/// managed lists and history place it there (wanted as anime, or its folder's library has the
/// anime category). One superseded by another download that brought its item in isn't counted.
pub(super) async fn downloads_failed(pool: &SqlitePool, found: &mut Found) -> anyhow::Result<()> {
    let failed = format!(
        "d.state = 'failed' AND {} IS NULL",
        crate::downloads::superseded_by("d")
    );
    for (area, failed) in downloads_by_area(pool, &failed).await? {
        if failed > 0 {
            found.add(
                area,
                Level::Problem,
                "downloads_failed",
                format!("{} failed.", plural(failed, "download", "downloads")),
                failed,
                None,
            );
        }
    }
    Ok(())
}

/// Downloads that wait for an admin because of what's in them (`transfer::contents`).
pub(super) async fn downloads_held(pool: &SqlitePool, found: &mut Found) -> anyhow::Result<()> {
    for (area, held) in downloads_by_area(pool, "d.held IS NOT NULL").await? {
        if held > 0 {
            found.add(
                area,
                Level::Waiting,
                "downloads_held",
                format!(
                    "{} held because of what's in {}: import or {} {}.",
                    plural(held, "download is", "downloads are"),
                    if held == 1 { "it" } else { "them" },
                    if area == "books" { "refuse" } else { "block" },
                    if held == 1 { "it" } else { "them" },
                ),
                held,
                None,
            );
        }
    }
    Ok(())
}

/// How many downloads `which` (a condition on `downloads d`) fits, in each area downloads are
/// listed in.
async fn downloads_by_area(
    pool: &SqlitePool,
    which: &str,
) -> sqlx::Result<[(&'static str, i64); 5]> {
    let (movies, series, anime, music, books): (i64, i64, i64, i64, i64) =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT count(d.wanted_movie_id),
                count(CASE WHEN t.service = 'series' THEN 1 END),
                count(CASE WHEN t.service = 'anime' THEN 1 END),
                count(d.wanted_album_id) + count(d.wanted_song_id),
                count(d.wanted_book_id) + count(d.wanted_comic_id)
         FROM downloads d
         LEFT JOIN title_event_titles t ON t.kind = 'series' AND t.wanted_id = d.wanted_series_id
         WHERE {which}"
        )))
        .fetch_one(pool)
        .await?;
    Ok([
        ("movies", movies),
        ("series", series),
        ("anime", anime),
        ("music", music),
        ("books", books),
    ])
}

/// Torrents Deluge stopped with an error (its disk is full, their files are gone): nothing goes on
/// until it's put right there.
pub(super) async fn downloads_stopped(pool: &SqlitePool, found: &mut Found) -> anyhow::Result<()> {
    let stopped = "d.state = 'downloading' AND d.source = 'torrent' AND d.message LIKE 'Deluge: %'";
    for (area, stopped) in downloads_by_area(pool, stopped).await? {
        if stopped > 0 {
            found.add(
                area,
                Level::Problem,
                "downloads_stopped",
                format!(
                    "Deluge stopped {} with an error: put it right in Deluge, or take {} off the list.",
                    plural(stopped, "download", "downloads"),
                    if stopped == 1 { "it" } else { "them" },
                ),
                stopped,
                None,
            );
        }
    }
    Ok(())
}
