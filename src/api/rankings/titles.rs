//! What a ranked title is, and which list it belongs to.

use super::super::media::anime_sql;
use super::super::music::{ALBUM_COLUMNS, AlbumRow, Shown};
use super::super::watch_stats::titles as watched;
use super::*;
use crate::access::Access;

/// The list a title counts under, as the stats pages tell them apart: anime is a series wanted
/// as anime, or anything in an anime library. None for one that isn't there, or that this
/// person may not see.
pub(in crate::api) async fn list_of(
    pool: &SqlitePool,
    access: &Access,
    (kind, id): Title,
) -> sqlx::Result<Option<List>> {
    let sql = match kind {
        Kind::Movie => format!(
            "SELECT CASE WHEN l.category IS 'anime' THEN 'anime' ELSE 'movies' END
             FROM movies x JOIN libraries l ON l.id = x.library_id WHERE x.id = ? AND {}",
            access.movie_sql("x")
        ),
        Kind::Series => format!(
            "SELECT CASE WHEN {} THEN 'anime' ELSE 'shows' END
             FROM series x JOIN libraries l ON l.id = x.library_id WHERE x.id = ? AND {}",
            anime_sql("x", "l"),
            access.series_sql("x")
        ),
        Kind::Book => format!(
            "SELECT 'books' FROM book_editions e WHERE e.work_id = ? AND {} LIMIT 1",
            access.edition_sql("e")
        ),
        Kind::BookSeries => format!(
            "SELECT 'books' FROM book_editions e JOIN book_works w ON w.id = e.work_id
             WHERE w.series_id = ? AND {} LIMIT 1",
            access.edition_sql("e")
        ),
        Kind::Album => format!(
            "SELECT 'albums' FROM music_albums x WHERE x.id = ? AND {}",
            access.album_sql("x")
        ),
    };
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_optional(pool)
        .await
}

fn json_of(
    kind: Kind,
    id: i64,
    (title, by): (&Value, &Value),
    year: &Value,
    poster: &Value,
) -> Value {
    json!({ "kind": kind, "id": id, "title": title, "by": by, "year": year, "poster": poster })
}

/// Those of `titles` this person may see, whether or not their files are still there.
pub(in crate::api) async fn known(
    pool: &SqlitePool,
    access: &Access,
    archive: bool,
    titles: &[Title],
) -> sqlx::Result<HashMap<Title, Value>> {
    let ids = |kind: Kind| -> Vec<i64> {
        let of_kind = titles.iter().filter(|(k, _)| *k == kind);
        of_kind.map(|(_, id)| *id).collect()
    };
    let mut known = HashMap::new();
    let films: Vec<watched::Title> = ids(Kind::Movie)
        .into_iter()
        .map(watched::Title::Movie)
        .chain(ids(Kind::Series).into_iter().map(watched::Title::Series))
        .collect();
    if !films.is_empty() {
        for (title, is) in watched::known(pool, access, films.iter()).await? {
            let (kind, id) = match title {
                watched::Title::Movie(id) => (Kind::Movie, id),
                watched::Title::Series(id) => (Kind::Series, id),
            };
            let is = is.json();
            let named = (&is["title"], &Value::Null);
            let json = json_of(kind, id, named, &is["year"], &is["poster"]);
            known.insert((kind, id), json);
        }
    }
    for kind in [Kind::Book, Kind::BookSeries] {
        let ids = ids(kind);
        if !ids.is_empty() {
            for (id, json) in books(pool, access, kind, &ids).await? {
                known.insert((kind, id), json);
            }
        }
    }
    let ids = ids(Kind::Album);
    if !ids.is_empty() {
        for (id, json) in albums(pool, access, archive, &ids).await? {
            known.insert((Kind::Album, id), json);
        }
    }
    Ok(known)
}

#[derive(sqlx::FromRow)]
struct BookRow {
    id: i64,
    title: String,
    /// A JSON array of its authors, in order.
    authors: String,
    /// The edition shown, when it has a cover.
    cover: Option<i64>,
}

/// Books, or series of them, each told by the first edition of it this person may see: one
/// still there before one that's gone, and a series' first volume.
async fn books(
    pool: &SqlitePool,
    access: &Access,
    kind: Kind,
    ids: &[i64],
) -> sqlx::Result<Vec<(i64, Value)>> {
    let (group, name) = match kind {
        Kind::BookSeries => ("w.series_id", "s.name"),
        _ => ("w.id", "w.title"),
    };
    let rows: Vec<BookRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT o.id, o.title, o.cover,
             (SELECT json_group_array(name) FROM (SELECT p.name
                  FROM book_credits c JOIN book_people p ON p.id = c.person_id
                  WHERE c.edition_id = o.edition AND c.role = 'author' ORDER BY c.position))
                 AS authors
         FROM (SELECT {group} AS id, {name} AS title, e.id AS edition,
                   CASE WHEN e.cover IS NOT NULL THEN e.id END AS cover,
                   row_number() OVER (PARTITION BY {group}
                       ORDER BY e.missing_since IS NOT NULL, w.chapter,
                           w.series_order IS NULL, w.series_order, e.id) AS nth
               FROM book_editions e JOIN book_works w ON w.id = e.work_id
               LEFT JOIN book_series s ON s.id = w.series_id
               WHERE {group} IN (SELECT value FROM json_each(?)) AND {}) o
         WHERE o.nth = 1",
        access.edition_sql("e")
    )))
    .bind(json!(ids).to_string())
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let authors: Vec<String> = serde_json::from_str(&row.authors).unwrap_or_default();
            let by = (!authors.is_empty()).then(|| authors.join(", "));
            let poster = row
                .cover
                .map(|id| format!("/api/v1/books/editions/{id}/cover.jpg"));
            let named = (&json!(row.title), &json!(by));
            let json = json_of(kind, row.id, named, &Value::Null, &json!(poster));
            (row.id, json)
        })
        .collect())
}

async fn albums(
    pool: &SqlitePool,
    access: &Access,
    archive: bool,
    ids: &[i64],
) -> sqlx::Result<Vec<(i64, Value)>> {
    let rows: Vec<AlbumRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ALBUM_COLUMNS} FROM music_albums a
         LEFT JOIN mb_releases r ON r.id = a.match_release_id
         WHERE a.id IN (SELECT value FROM json_each(?)) AND {}",
        access.album_sql("a")
    )))
    .bind(json!(ids).to_string())
    .fetch_all(pool)
    .await?;
    Ok(rows
        .iter()
        .map(|row| {
            let is = row.to_json(Shown { archive });
            let named = (&is["title"], &is["artist"]);
            let json = json_of(Kind::Album, row.id, named, &is["year"], &is["cover"]);
            (row.id, json)
        })
        .collect())
}
