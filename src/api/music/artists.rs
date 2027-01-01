//! Artists and genres: the lists and one artist with their albums and the albums they appear on,
//! each artist with their portrait.

use super::*;
use crate::artist_portraits::Credit;
use crate::library::ARTIST_MBID;

#[derive(Deserialize)]
pub(super) struct ArtistQuery {
    pub(super) q: Option<String>,
    /// `name` (default) or `recent` (newest album first).
    pub(super) sort: Option<String>,
    pub(super) limit: Option<i64>,
    pub(super) offset: Option<i64>,
}

#[derive(sqlx::FromRow)]
pub(super) struct ArtistRow {
    pub(super) id: i64,
    pub(super) name: String,
    pub(super) mb_artist_id: Option<String>,
    pub(super) albums: i64,
    /// Other artists' albums with a track crediting them.
    pub(super) appears_on: i64,
    /// Whether their albums the user may see give them a picture of their own.
    pub(super) own_picture: bool,
    /// The name's reading in Latin letters and English, when there are any
    /// ([`crate::title_readings`]).
    pub(super) name_reading: Option<String>,
    pub(super) name_english: Option<String>,
}

impl ArtistRow {
    /// The artist as the music API shows them, with `commons`, their Commons portrait's credit
    /// when they have one; a picture of their own comes first, with no credit.
    pub(super) fn to_json(&self, commons: Option<&Credit>) -> Value {
        let credit = commons.filter(|_| !self.own_picture);
        let portrait = (self.own_picture || credit.is_some())
            .then(|| crate::artist_portraits::library_url(self.id));
        json!({ "id": self.id, "name": self.name, "name_reading": self.name_reading,
                "name_english": self.name_english, "mb_artist_id": self.mb_artist_id,
                "albums": self.albums, "appears_on": self.appears_on,
                "portrait": portrait, "portrait_credit": credit })
    }
}

/// `rows` as the music API shows them, in order, with their portraits.
async fn artists_json(pool: &SqlitePool, rows: &[ArtistRow]) -> Result<Vec<Value>, ApiError> {
    let artists: Vec<&str> = rows
        .iter()
        .filter(|r| !r.own_picture)
        .filter_map(|r| r.mb_artist_id.as_deref())
        .collect();
    let credits = crate::artist_portraits::credits(pool, &artists, crate::db::unix_now()).await?;
    Ok(rows
        .iter()
        .map(|r| r.to_json(r.mb_artist_id.as_ref().and_then(|a| credits.get(a))))
        .collect())
}

/// Whether album `a3` is one the artist `ar` appears on: present and seen by the user, not
/// their own, with a present track crediting them.
fn appears_on(access: &Access) -> String {
    format!(
        "a3.missing_since IS NULL AND a3.artist_id IS NOT ar.id AND {}
         AND EXISTS (SELECT 1 FROM music_track_artists ta
             JOIN music_tracks t3 ON t3.id = ta.track_id AND t3.missing_since IS NULL AND {}
             WHERE ta.artist_id = ar.id AND t3.album_id = a3.id)",
        access.album_sql("a3"),
        access.track_sql("t3")
    )
}

/// The columns of an artist item, over [`artist_from`], counting what the user may see.
pub(super) fn artist_columns(access: &Access) -> String {
    format!(
        "ar.id, ar.name, {ARTIST_MBID}, count(a.id) AS albums,
         (SELECT count(*) FROM music_albums a3 WHERE {}) AS appears_on,
         EXISTS (SELECT 1 {}) AS own_picture,
         nullif(ar.name_reading, '') AS name_reading, nullif(ar.name_english, '') AS name_english",
        appears_on(access),
        crate::artist_portraits::own_picture("ar.id", &access.album_sql("a5"))
    )
}

/// Artists with an album in the library now that the user may see, or a track there crediting
/// them (a featured artist, a duet's other half). Callers add their conditions with `AND`.
pub(super) fn artist_from(access: &Access) -> String {
    format!(
        "FROM music_artists ar
         LEFT JOIN music_albums a ON a.artist_id = ar.id AND a.missing_since IS NULL AND {}
         WHERE (a.id IS NOT NULL OR EXISTS (SELECT 1 FROM music_track_artists ta
             JOIN music_tracks t ON t.id = ta.track_id AND t.missing_since IS NULL AND {}
             WHERE ta.artist_id = ar.id))",
        access.album_sql("a"),
        access.track_sql("t")
    )
}

/// The artist an id stands for now: the one it joined, for an artist known only by name whose
/// albums joined the MusicBrainz artist of that name; else itself.
async fn joined(pool: &SqlitePool, id: i64) -> sqlx::Result<i64> {
    let joined: Option<i64> =
        sqlx::query_scalar("SELECT merged_into FROM music_artists WHERE id = ?")
            .bind(id)
            .fetch_optional(pool)
            .await?
            .flatten();
    Ok(joined.unwrap_or(id))
}

/// Artists in the library now that the user may see, by id (an artist that joined another by
/// the one it joined), as the music API shows them.
pub(in super::super) async fn artists_by_id(
    pool: &SqlitePool,
    access: &Access,
    ids: &[i64],
) -> Result<std::collections::HashMap<i64, Value>, ApiError> {
    let from = artist_from(access);
    let rows: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT id, coalesce(merged_into, id) FROM music_artists
         WHERE id IN (SELECT value FROM json_each(?))",
    )
    .bind(serde_json::to_string(ids).unwrap_or_else(|_| "[]".into()))
    .fetch_all(pool)
    .await?;
    let now: Vec<i64> = rows.iter().map(|(_, now)| *now).collect();
    let found: Vec<ArtistRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {} {from}
         AND ar.id IN (SELECT value FROM json_each(?)) GROUP BY ar.id",
        artist_columns(access)
    )))
    .bind(serde_json::to_string(&now).unwrap_or_else(|_| "[]".into()))
    .fetch_all(pool)
    .await?;
    let shown = artists_json(pool, &found).await?;
    Ok(rows
        .iter()
        .filter_map(|(asked, now)| {
            let at = found.iter().position(|r| r.id == *now)?;
            Some((*asked, shown[at].clone()))
        })
        .collect())
}

/// The artist an id stands for now ([`joined`]), when they're in the library now and the user
/// may see them.
pub(super) async fn artist_row(
    pool: &SqlitePool,
    access: &Access,
    id: i64,
) -> Result<Option<ArtistRow>, ApiError> {
    let id = joined(pool, id).await?;
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {} {} AND ar.id = ? GROUP BY ar.id",
        artist_columns(access),
        artist_from(access)
    )))
    .bind(id)
    .fetch_optional(pool)
    .await?)
}

pub(super) async fn list_artists(
    State(state): State<MusicState>,
    Extension(current): Extension<CurrentUser>,
    Query(query): Query<ArtistQuery>,
) -> Result<Json<Value>, ApiError> {
    let from = artist_from(&current.access);
    let (limit, offset) = paging(query.limit, query.offset)?;
    let by_name = "coalesce(ar.sort_key, ar.name) COLLATE NOCASE, ar.id";
    let order = match query.sort.as_deref().unwrap_or("name") {
        "name" => by_name.to_owned(),
        "recent" => "max(a.id) DESC".to_owned(),
        "match" => format!(
            "{}, {by_name}",
            closeness_sql("ar.search_key", "ar.sort_key", 5)
        ),
        _ => return Err(bad_request("sort is name, recent or match")),
    };
    let closest = compared(query.q.as_deref().unwrap_or_default());
    let q = pattern(query.q.as_deref());
    let folded = crate::search_keys::pattern(query.q.as_deref());
    let filter = "AND (?1 IS NULL OR ar.name LIKE ?1 ESCAPE '\\' OR ar.search_key LIKE ?2
        OR ar.reading_key LIKE ?2)";
    let total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(DISTINCT ar.id) {from} {filter}"
    )))
    .bind(&q)
    .bind(&folded)
    .fetch_one(&state.pool)
    .await?;
    let rows: Vec<ArtistRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {} {from} {filter}
         GROUP BY ar.id ORDER BY {order} LIMIT ?3 OFFSET ?4",
        artist_columns(&current.access)
    )))
    .bind(&q)
    .bind(&folded)
    .bind(limit)
    .bind(offset)
    .bind(&closest.0)
    .bind(&closest.1)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(json!({
        "total": total,
        "items": artists_json(&state.pool, &rows).await?,
    })))
}

pub(super) async fn artist(
    State(state): State<MusicState>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    // An artist whose albums joined another answers as that one; its `id` says which.
    let Some(row) = artist_row(&state.pool, &current.access, id).await? else {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "no such artist"));
    };
    let id = row.id;
    let albums: Vec<AlbumRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ALBUM_COLUMNS} FROM music_albums a
         LEFT JOIN mb_releases r ON r.id = a.match_release_id
         WHERE a.artist_id = ? AND a.missing_since IS NULL AND {}
         ORDER BY a.year IS NULL, a.year, a.title COLLATE NOCASE",
        current.access.album_sql("a")
    )))
    .bind(id)
    .fetch_all(&state.pool)
    .await?;
    let appears_on: Vec<AlbumRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ALBUM_COLUMNS} FROM music_albums a
         LEFT JOIN mb_releases r ON r.id = a.match_release_id
         WHERE a.id IN (SELECT a3.id FROM music_albums a3, music_artists ar
             WHERE ar.id = ? AND {})
         ORDER BY a.year IS NULL, a.year, a.title COLLATE NOCASE",
        appears_on(&current.access)
    )))
    .bind(id)
    .fetch_all(&state.pool)
    .await?;
    let mut body = artists_json(&state.pool, std::slice::from_ref(&row))
        .await?
        .remove(0);
    let shown = Shown {
        archive: state.coverart.is_some(),
    };
    body["album_list"] = json!(albums.iter().map(|a| a.to_json(shown)).collect::<Vec<_>>());
    body["appears_on_list"] = json!(
        appears_on
            .iter()
            .map(|a| a.to_json(shown))
            .collect::<Vec<_>>()
    );
    Ok(Json(body))
}

/// Every genre with how many tracks and albums have it, most tracks first (one request for a
/// genre row, as for movies and series).
pub(super) async fn genres(
    State(state): State<MusicState>,
    Extension(current): Extension<CurrentUser>,
) -> Result<Json<Value>, ApiError> {
    let rows: Vec<(String, i64, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT min(g.value), count(DISTINCT t.id), count(DISTINCT t.album_id)
         FROM music_tracks t, json_each(t.genres) g
         WHERE t.missing_since IS NULL AND {}
         GROUP BY lower(g.value) ORDER BY count(DISTINCT t.id) DESC, lower(g.value)",
        current.access.track_sql("t")
    )))
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(json!(
        rows.iter()
            .map(
                |(name, tracks, albums)| json!({ "name": name, "tracks": tracks, "albums": albums })
            )
            .collect::<Vec<_>>()
    )))
}

// ---------- Covers ----------
