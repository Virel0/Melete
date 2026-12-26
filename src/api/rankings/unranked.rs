//! What you've finished and not ranked yet, but for what you keep out of your stats. Each
//! list's rule is what's here now: a film watched, a series with every episode here watched, a
//! book read to its end, a comic series with every volume here read, an album with every song
//! here played. All of them count whether or not a history is kept, and what an import brought
//! too.

use super::super::media::anime_sql;
use super::super::music_replay::IS_PLAY;
use super::super::reading_stats::END;
use super::*;

/// How many are given when the app doesn't say, and at most.
const DEFAULT_LIMIT: usize = 20;
const MAX_LIMIT: usize = 100;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Asked {
    list: List,
    limit: Option<usize>,
}

pub(super) async fn unranked(
    State(state): State<RankingState>,
    Extension(current): Extension<CurrentUser>,
    Query(asked): Query<Asked>,
) -> Result<Json<Value>, ApiError> {
    let limit = asked.limit.unwrap_or(DEFAULT_LIMIT);
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(bad_request("limit is 1 to 100"));
    }
    let mut done = Vec::new();
    for kind in kinds(asked.list) {
        done.extend(finished(&state.pool, current.user.id, asked.list, *kind).await?);
    }
    let titles: Vec<Title> = done.iter().map(|(title, _)| *title).collect();
    let known = titles::known(&state.pool, &current.access, state.archive, &titles).await?;
    done.retain(|(title, _)| known.contains_key(title));
    done.sort_by_key(|(title, at)| (std::cmp::Reverse(*at), title.1));
    let items: Vec<Value> = done
        .iter()
        .take(limit)
        .map(|(title, at)| json!({ "title": known.get(title), "finished_at": at }))
        .collect();
    Ok(Json(
        json!({ "list": asked.list, "total": done.len(), "items": items }),
    ))
}

fn kinds(list: List) -> &'static [Kind] {
    match list {
        List::Anime => &[Kind::Movie, Kind::Series],
        List::Movies => &[Kind::Movie],
        List::Shows => &[Kind::Series],
        List::Books => &[Kind::Book, Kind::BookSeries],
        List::Albums => &[Kind::Album],
    }
}

/// The titles of `kind` in `list` that `me` finished and hasn't ranked, with when, in Unix
/// seconds.
async fn finished(
    pool: &SqlitePool,
    me: i64,
    list: List,
    kind: Kind,
) -> sqlx::Result<Vec<(Title, i64)>> {
    let sql = match kind {
        Kind::Movie => format!(
            "SELECT f.movie_id AS id, max(p.updated_at) AS at FROM playback_progress p
             JOIN media_files f ON f.id = p.file_id
             JOIN movies m ON m.id = f.movie_id JOIN libraries l ON l.id = m.library_id
             WHERE p.user_id = ?1 AND p.watched = 1 AND (l.category IS 'anime') = {}
             GROUP BY f.movie_id",
            i64::from(list == List::Anime)
        ),
        // An episode in several files is watched when any of them is; specials aside.
        Kind::Series => format!(
            "SELECT series_id AS id, max(at) AS at FROM (
                 SELECT f.series_id, max(coalesce(p.watched, 0)) AS watched,
                     max(CASE WHEN p.watched = 1 THEN p.updated_at END) AS at
                 FROM media_files f JOIN series s ON s.id = f.series_id
                 JOIN libraries l ON l.id = s.library_id
                 LEFT JOIN playback_progress p ON p.file_id = f.id AND p.user_id = ?1
                 WHERE f.missing_since IS NULL AND f.season > 0 AND f.episode IS NOT NULL
                     AND {} = {}
                     AND f.series_id IN (SELECT w.series_id FROM playback_progress wp
                         JOIN media_files w ON w.id = wp.file_id
                         WHERE wp.user_id = ?1 AND wp.watched = 1)
                 GROUP BY f.series_id, f.season, f.episode, f.episode_end)
             GROUP BY series_id HAVING min(watched) = 1",
            anime_sql("s", "l"),
            i64::from(list == List::Anime)
        ),
        Kind::Book => format!(
            "{} SELECT work_id AS id, at FROM read WHERE NOT comic",
            read()
        ),
        Kind::BookSeries => format!(
            "{} SELECT w.series_id AS id, max(r.at) AS at FROM book_works w
             LEFT JOIN read r ON r.work_id = w.id
             WHERE w.series_id IN (SELECT s.series_id FROM read o JOIN book_works s
                     ON s.id = o.work_id WHERE o.comic)
                 AND EXISTS (SELECT 1 FROM book_editions e
                     WHERE e.work_id = w.id AND e.missing_since IS NULL)
             GROUP BY w.series_id HAVING count(*) = count(r.work_id)",
            read()
        ),
        Kind::Album => format!(
            "SELECT album_id AS id, max(at) AS at FROM (
                 SELECT t.album_id, t.id, max(p.started_at) / 1000 AS at
                 FROM music_tracks t LEFT JOIN music_plays p
                     ON p.track_id = t.id AND p.user_id = ?1 AND {IS_PLAY}
                 WHERE t.missing_since IS NULL AND t.album_id IN (SELECT h.album_id
                     FROM music_plays hp JOIN music_tracks h ON h.id = hp.track_id
                     WHERE hp.user_id = ?1)
                 GROUP BY t.album_id, t.id)
             GROUP BY album_id HAVING count(*) = count(at)"
        ),
    };
    let column = kind.column();
    let rows: Vec<(i64, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT d.id, d.at FROM ({sql}) d WHERE d.id NOT IN (SELECT r.{column} FROM rankings r
             WHERE r.user_id = ?1 AND r.{column} IS NOT NULL) AND NOT {}",
        crate::left_out::sql(kind, "d.id")
    )))
    .bind(me)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|(id, at)| ((kind, id), at)).collect())
}

/// SQL: `read`, the works `?1` got to the end of in any edition, with when, by where they are
/// now or got at most; `comic` for a volume of a comic series, which is ranked by its series.
/// The end is where the stats have it: most of the way, or a short comic's last page.
fn read() -> String {
    format!(
        "WITH read AS (
             SELECT e.work_id, max(g.at) AS at,
                 max(l.kind = 'comics' AND w.series_id IS NOT NULL) AS comic
             FROM (SELECT edition_id, total_progression AS far, updated_at / 1000 AS at
                   FROM book_progress WHERE user_id = ?1
                   UNION ALL
                   SELECT edition_id, furthest, last_at / 1000
                   FROM reading_history WHERE user_id = ?1) g
             JOIN book_editions e ON e.id = g.edition_id
             JOIN book_works w ON w.id = e.work_id
             JOIN libraries l ON l.id = e.library_id
             WHERE g.far >= min({END}, CASE WHEN e.pages > 1 THEN 1.0 - 1.5 / e.pages ELSE 1.0 END)
             GROUP BY e.work_id)"
    )
}
