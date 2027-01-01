//! Albums: the list, one album with its tracks, and the columns other music routes share.

use super::*;

/// The columns of an album item, from `music_albums a LEFT JOIN mb_releases r`.
pub(in super::super) const ALBUM_COLUMNS: &str =
    "a.id, a.title, a.artist_id, a.artist_name, a.year, a.compilation,
    (SELECT count(*) FROM music_tracks t WHERE t.album_id = a.id AND t.missing_since IS NULL)
        AS tracks,
    (SELECT sum(t.duration_seconds) FROM music_tracks t
        WHERE t.album_id = a.id AND t.missing_since IS NULL) AS duration_seconds,
    a.cover_file IS NOT NULL OR EXISTS (SELECT 1 FROM music_tracks t
        WHERE t.album_id = a.id AND t.missing_since IS NULL AND t.has_picture = 1) AS own_cover,
    coalesce(r.cover_front, 0) AS archive_cover,
    EXISTS (SELECT 1 FROM album_named_covers n WHERE n.album_id = a.id AND n.digest IS NOT NULL
        AND n.artist = a.artist_name AND n.title = a.title) AS named_cover,
    a.motion_file IS NOT NULL AS motion,
    (SELECT c.colours FROM music_cover_colours c WHERE c.album_id = a.id) AS colours,
    coalesce(a.match_release_id, a.mb_release_id) AS mb_release_id,
    coalesce(a.match_release_group_id, a.mb_release_group_id) AS mb_release_group_id,
    coalesce((SELECT ar.mb_artist_id FROM music_artists ar WHERE ar.id = a.artist_id),
        (SELECT json_extract(c.artist_credit, '$[0].id') FROM mb_releases c
         WHERE c.id = a.match_release_id AND json_array_length(c.artist_credit) = 1))
        AS mb_artist_id,
    a.match_status, r.primary_type, coalesce(r.secondary_types, '[]') AS secondary_types,
    nullif(a.title_reading, '') AS title_reading, nullif(a.title_english, '') AS title_english,
    nullif(a.artist_reading, '') AS artist_reading,
    nullif(a.artist_english, '') AS artist_english";

#[derive(sqlx::FromRow)]
pub(in super::super) struct AlbumRow {
    pub(in super::super) id: i64,
    pub(super) title: String,
    pub(super) artist_id: Option<i64>,
    pub(super) artist_name: String,
    pub(super) year: Option<i64>,
    pub(super) compilation: bool,
    pub(super) tracks: i64,
    pub(super) duration_seconds: Option<f64>,
    pub(super) own_cover: bool,
    pub(super) archive_cover: bool,
    /// A cover found by name for the album as it's named now ([`crate::named_covers`]).
    pub(super) named_cover: bool,
    pub(super) motion: bool,
    /// The cover's colours, as the cover-colouring job worked them out.
    pub(super) colours: Option<String>,
    pub(super) mb_release_id: Option<String>,
    pub(super) mb_release_group_id: Option<String>,
    /// The album artist's: from the tags, else from the matched release when one artist is
    /// credited.
    pub(super) mb_artist_id: Option<String>,
    pub(super) match_status: Option<String>,
    /// The matched release group's type (Album, Single, EP…), and its secondary types as JSON.
    pub(super) primary_type: Option<String>,
    pub(super) secondary_types: String,
    /// Readings in Latin letters and English, when there are any ([`crate::title_readings`]).
    pub(super) title_reading: Option<String>,
    pub(super) title_english: Option<String>,
    pub(super) artist_reading: Option<String>,
    pub(super) artist_english: Option<String>,
}

/// What a caller sees of an album: the Cover Art Archive's covers (with MusicBrainz matching
/// on).
#[derive(Debug, Clone, Copy)]
pub(in super::super) struct Shown {
    pub(in super::super) archive: bool,
}

impl AlbumRow {
    pub(in super::super) fn to_json(&self, shown: Shown) -> Value {
        let has_cover = self.own_cover || (shown.archive && self.archive_cover) || self.named_cover;
        json!({
            "id": self.id,
            "title": self.title,
            "title_reading": self.title_reading,
            "title_english": self.title_english,
            "artist_id": self.artist_id,
            "artist": self.artist_name,
            "artist_reading": self.artist_reading,
            "artist_english": self.artist_english,
            "year": self.year,
            "compilation": self.compilation,
            "tracks": self.tracks,
            "duration_seconds": self.duration_seconds,
            "cover": has_cover.then(|| format!("/api/v1/music/albums/{}/cover", self.id)),
            "motion_cover": self
                .motion
                .then(|| format!("/api/v1/music/albums/{}/motion", self.id)),
            // Only beside the cover they came from.
            "colours": self
                .colours
                .as_deref()
                .filter(|_| has_cover)
                // As the type is now: an older record's missing palette is empty.
                .and_then(|c| serde_json::from_str::<crate::cover_colours::Colours>(c).ok()),
            "mb_release_id": self.mb_release_id,
            "mb_release_group_id": self.mb_release_group_id,
            "mb_artist_id": self.mb_artist_id,
            "match_status": self.match_status,
            "primary_type": self.primary_type,
            "secondary_types": serde_json::from_str::<Value>(&self.secondary_types)
                .unwrap_or_else(|_| json!([])),
        })
    }
}

/// Present albums by id that `access` lets the user see, as the music API shows them; other
/// ids are left out.
pub(in super::super) async fn albums_by_id(
    pool: &SqlitePool,
    access: &Access,
    shown: Shown,
    ids: &[i64],
) -> sqlx::Result<std::collections::HashMap<i64, Value>> {
    let rows: Vec<AlbumRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ALBUM_COLUMNS} FROM music_albums a
         LEFT JOIN mb_releases r ON r.id = a.match_release_id
         WHERE a.missing_since IS NULL AND a.id IN (SELECT value FROM json_each(?)) AND {}",
        access.album_sql("a")
    )))
    .bind(serde_json::to_string(ids).unwrap_or_else(|_| "[]".into()))
    .fetch_all(pool)
    .await?;
    Ok(rows.iter().map(|r| (r.id, r.to_json(shown))).collect())
}

#[derive(Deserialize)]
pub(super) struct AlbumQuery {
    /// Part of the title or artist, or of their readings in Latin letters or English; case,
    /// accents, spaces and punctuation aside.
    pub(super) q: Option<String>,
    /// Comma-separated artist ids.
    pub(super) artist_id: Option<String>,
    pub(super) genre: Option<String>,
    /// Genres separated by semicolons: albums with a track of any of them (case-insensitive).
    pub(super) genres: Option<String>,
    /// The first and last year of the albums shown (the album's year), either end open.
    pub(super) year_from: Option<i64>,
    pub(super) year_to: Option<i64>,
    /// `true`: only the albums the caller likes, and those with a track they like.
    pub(super) liked: Option<bool>,
    /// `artist` (default), `title`, `year` (newest first), `recent` or `random`.
    pub(super) sort: Option<String>,
    /// For `random`: the shuffle to page through, as the first page answered.
    pub(super) seed: Option<u32>,
    pub(super) limit: Option<i64>,
    pub(super) offset: Option<i64>,
}

/// The ORDER BY a list of albums' `sort` asks for, empty for `random`; `match` compares what's
/// bound at ?12 and ?13.
fn album_order(sort: Option<&str>) -> Result<String, ApiError> {
    let title = "coalesce(a.sort_key, a.title) COLLATE NOCASE, a.id";
    Ok(match sort.unwrap_or("artist") {
        "artist" => {
            format!("coalesce(a.artist_sort_key, a.artist_name) COLLATE NOCASE, a.year, {title}")
        }
        "title" => title.to_owned(),
        "year" => format!("a.year IS NULL, a.year DESC, {title}"),
        "recent" => "a.id DESC".to_owned(),
        "random" => String::new(),
        "match" => format!(
            "{}, {title}",
            closeness_sql("a.search_key", "a.sort_key", 12)
        ),
        _ => {
            return Err(bad_request(
                "sort is artist, title, year, recent, random or match",
            ));
        }
    })
}

pub(super) async fn list_albums(
    State(state): State<MusicState>,
    Extension(current): Extension<CurrentUser>,
    Query(query): Query<AlbumQuery>,
) -> Result<Json<Value>, ApiError> {
    let (limit, offset) = paging(query.limit, query.offset)?;
    let artists = ids(query.artist_id.as_deref(), "artist_id")?;
    let genres = genre_list(query.genres.as_deref())?;
    let (year_from, year_to) = years(query.year_from, query.year_to)?;
    let (liked_albums, liked_tracks) = if query.liked == Some(true) {
        let me = current.user.id;
        let albums: Vec<i64> = crate::aoide::likes::liked_albums(&state.pool, me, &current.access)
            .await?
            .into_iter()
            .filter_map(|(album, _)| album)
            .collect();
        let tracks = Liked::of(&state.pool, me).await?;
        (Some(json!(albums).to_string()), Some(tracks.ids_json()))
    } else {
        (None, None)
    };
    let order = album_order(query.sort.as_deref())?;
    let closest = compared(query.q.as_deref().unwrap_or_default());
    let from = format!(
        "FROM music_albums a LEFT JOIN mb_releases r ON r.id = a.match_release_id
         WHERE a.missing_since IS NULL AND {}
           AND (?1 IS NULL OR a.title LIKE ?1 ESCAPE '\\' OR a.artist_name LIKE ?1 ESCAPE '\\'
                OR a.search_key LIKE ?4 OR a.reading_key LIKE ?4)
           AND (?2 IS NULL OR a.artist_id IN (SELECT value FROM json_each(?2)))
           AND (?3 IS NULL OR EXISTS (SELECT 1 FROM music_tracks t, json_each(t.genres) g
               WHERE t.album_id = a.id AND t.missing_since IS NULL AND g.value = ?3 COLLATE NOCASE))
           AND (?5 IS NULL OR EXISTS (SELECT 1 FROM music_tracks t, json_each(t.genres) g,
                   json_each(?5) w
               WHERE t.album_id = a.id AND t.missing_since IS NULL
                   AND g.value = w.value COLLATE NOCASE))
           AND (?6 IS NULL OR a.year >= ?6)
           AND (?7 IS NULL OR a.year <= ?7)
           AND (?8 IS NULL OR a.id IN (SELECT value FROM json_each(?8))
                OR EXISTS (SELECT 1 FROM music_tracks t WHERE t.album_id = a.id
                    AND t.missing_since IS NULL AND t.id IN (SELECT value FROM json_each(?9))))",
        current.access.album_sql("a")
    );
    let q = pattern(query.q.as_deref());
    let folded = crate::search_keys::pattern(query.q.as_deref());
    // The filters, bound to each query in turn.
    macro_rules! filtered {
        ($query:expr) => {
            $query
                .bind(&q)
                .bind(&artists)
                .bind(&query.genre)
                .bind(&folded)
                .bind(&genres)
                .bind(year_from)
                .bind(year_to)
                .bind(&liked_albums)
                .bind(&liked_tracks)
        };
    }
    let shown = Shown {
        archive: state.coverart.is_some(),
    };
    if order.is_empty() {
        // Random: every album that fits, shuffled.
        let ids: Vec<i64> = filtered!(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT a.id {from}"
        ))))
        .fetch_all(&state.pool)
        .await?;
        let seed = seed_or_new(query.seed);
        let (total, page) = shuffled_page(ids, seed, limit, offset);
        let found = albums_by_id(&state.pool, &current.access, shown, &page).await?;
        return Ok(Json(json!({
            "total": total,
            "seed": seed,
            "items": page.iter().filter_map(|id| found.get(id)).collect::<Vec<_>>(),
        })));
    }
    let total: i64 = filtered!(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) {from}"
    ))))
    .fetch_one(&state.pool)
    .await?;
    let rows: Vec<AlbumRow> = filtered!(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ALBUM_COLUMNS} {from} ORDER BY {order} LIMIT ?10 OFFSET ?11"
    ))))
    .bind(limit)
    .bind(offset)
    .bind(&closest.0)
    .bind(&closest.1)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(json!({
        "total": total,
        "items": rows.iter().map(|r| r.to_json(shown)).collect::<Vec<_>>(),
    })))
}

pub(super) async fn album(
    State(state): State<MusicState>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    if !current.access.sees_album(&state.pool, id).await? {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "no such album"));
    }
    let row: Option<AlbumRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ALBUM_COLUMNS} FROM music_albums a
         LEFT JOIN mb_releases r ON r.id = a.match_release_id
         WHERE a.id = ? AND a.missing_since IS NULL"
    )))
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;
    let Some(row) = row else {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "no such album"));
    };
    let (library, release): (String, Option<String>) = sqlx::query_as(
        "SELECT l.name,
             (SELECT json_object('title', r.title, 'date', r.date, 'country', r.country,
                  'status', r.status, 'primary_type', r.primary_type,
                  'secondary_types', json(r.secondary_types),
                  'first_release_date', r.first_release_date)
              FROM mb_releases r WHERE r.id = a.match_release_id)
         FROM music_albums a JOIN libraries l ON l.id = a.library_id WHERE a.id = ?",
    )
    .bind(id)
    .fetch_one(&state.pool)
    .await?;
    let tracks = tracks_where(&state.pool, current.user.id, "t.album_id = ?1", Some(id)).await?;
    let mut genres: Vec<String> = Vec::new();
    for track in &tracks {
        for genre in track["genres"].as_array().into_iter().flatten() {
            let genre = genre.as_str().unwrap_or_default();
            if !genres.iter().any(|g| g.eq_ignore_ascii_case(genre)) {
                genres.push(genre.to_owned());
            }
        }
    }
    let shown = Shown {
        archive: state.coverart.is_some(),
    };
    let mut body = row.to_json(shown);
    let liked =
        crate::aoide::likes::liked_albums(&state.pool, current.user.id, &current.access).await?;
    body["liked"] = json!(liked.iter().any(|(album, _)| *album == Some(id)));
    body["library"] = json!(library);
    body["genres"] = json!(genres);
    body["release"] = match release {
        Some(release) => serde_json::from_str(&release)?,
        None => Value::Null,
    };
    body["track_list"] = json!(tracks);
    Ok(Json(body))
}

// ---------- Tracks ----------
