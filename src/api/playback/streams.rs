//! Stream links for a file and the streams they open, with byte ranges so players can seek.

use super::*;

/// Creates a stream URL for a file, with where to resume and the tracks to play it with.
pub(super) async fn play(
    State(pool): State<SqlitePool>,
    State(SubtitleCache(subtitles)): State<SubtitleCache>,
    Extension(current): Extension<CurrentUser>,
    Path(file_id): Path<i64>,
    Query(asked): Query<PlayedAs>,
    limit: Option<Extension<crate::ways_in::VideoLimit>>,
) -> Result<Json<Value>, ApiError> {
    require_playable(&pool, &current.access, file_id).await?;
    require_played_as(&pool, file_id, &asked).await?;
    answering(&pool, file_id).await?;
    let user_file = (current.user.id, file_id);
    let tracks = super::super::languages::picked(&pool, user_file, &subtitles).await?;
    let (token, expires_at) = create_play_session(&pool, current.token_id, file_id, None).await?;
    let progress = load_progress(&pool, current.user.id, file_id)
        .await?
        .unwrap_or_default();
    Ok(Json(json!({
        "stream_url": format!("/api/v1/stream/{token}"),
        "expires_at": expires_at,
        "resume_seconds": progress.position_seconds,
        "duration_seconds": progress.duration_seconds,
        "watched": progress.watched,
        "segments": super::super::segments::of_file(&pool, file_id, current.user.id).await?,
        "tracks": tracks,
        "max_bitrate": way_limit(limit),
    })))
}

/// Creates a stream link for a file and returns its token and expiry. With `transcode`
/// settings the token also opens an HLS playlist of the file re-encoded with them.
pub(in super::super) async fn create_play_session(
    pool: &SqlitePool,
    token_id: i64,
    file_id: i64,
    transcode: Option<&str>,
) -> Result<(String, i64), ApiError> {
    let now = unix_now();
    // An extra's links are kept apart, since a file's link must name a library file.
    let (table, row) = if crate::trailers::is_trailer_id(file_id) {
        (
            ("trailer_play_sessions", "trailer_id"),
            file_id - crate::trailers::ID_BASE,
        )
    } else if extras::is_extra_id(file_id) {
        (("extra_play_sessions", "extra_id"), file_id)
    } else {
        (("play_sessions", "file_id"), file_id)
    };
    let (sessions, column) = table;
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "DELETE FROM {sessions} WHERE expires_at <= ?"
    )))
    .bind(now)
    .execute(pool)
    .await?;
    let token = auth::random_token(STREAM_PREFIX)?;
    let expires_at = now + STREAM_LIFETIME;
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO {sessions} (token_hash, token_id, {column}, created_at, expires_at, transcode)
         VALUES (?, ?, ?, ?, ?, ?)"
    )))
    .bind(auth::token_hash(&token))
    .bind(token_id)
    .bind(row)
    .bind(now)
    .bind(expires_at)
    .bind(transcode)
    .execute(pool)
    .await?;
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "DELETE FROM {sessions} WHERE token_id = ?1 AND id NOT IN
             (SELECT id FROM {sessions} WHERE token_id = ?1 ORDER BY id DESC LIMIT ?2)"
    )))
    .bind(token_id)
    .bind(MAX_STREAMS_PER_TOKEN)
    .execute(pool)
    .await?;
    Ok((token, expires_at))
}

/// Streams a file for a stream URL, with byte ranges so players can seek. Through a way in with
/// a video limit, a file over it is refused, downloads included.
pub(super) async fn stream(
    State(pool): State<SqlitePool>,
    Path(token): Path<String>,
    limit: Option<Extension<crate::ways_in::VideoLimit>>,
    request: Request,
) -> Result<Response, ApiError> {
    let gone = || {
        ApiError::new(
            StatusCode::NOT_FOUND,
            "this stream link is unknown or has expired; ask to play again",
        )
    };
    if !token.starts_with(STREAM_PREFIX) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "not a stream link"));
    }
    let row: Option<(String, String, i64, i64, Option<i64>)> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT root, rel_path, token_id, file_id, guest_id FROM {LINKS}
             WHERE token_hash = ? AND expires_at > ?"
        )))
        .bind(auth::token_hash(&token))
        .bind(unix_now())
        .fetch_optional(&pool)
        .await?;
    let Some((root, rel_path, token_id, file_id, guest_id)) = row else {
        return Err(gone());
    };
    if !link_sees(&pool, (token_id, guest_id), file_id).await? {
        return Err(gone());
    }
    // A guest's stream is held to their party's cap too.
    let cap = match guest_id {
        Some(guest) => guest_cap(&pool, guest).await?,
        None => None,
    };
    if let Some(limit) = lower(way_limit(limit), cap) {
        within_limit(limit, stored_bitrate(&pool, file_id).await?)?;
    }
    let path = resolve(&root, &rel_path).await?;
    let response = ServeFile::new(path).try_call(request).await?;
    Ok(response.map(Body::new))
}

/// The lower of two limits, either of which may be missing.
pub(in super::super) fn lower(a: Option<i64>, b: Option<i64>) -> Option<i64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// The bits a second a guest's party holds guests' streams to.
pub(in super::super) async fn guest_cap(
    pool: &SqlitePool,
    guest_id: i64,
) -> Result<Option<i64>, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT p.guest_max_bitrate FROM watch_party_guests g
         JOIN watch_parties p ON p.id = g.party_id WHERE g.id = ?",
    )
    .bind(guest_id)
    .fetch_optional(pool)
    .await?
    .flatten())
}

/// Creates a stream link for a watch party guest, for the file their party plays; with
/// `transcode` settings it opens an HLS playlist of it re-encoded with them.
pub(in super::super) async fn create_guest_link(
    pool: &SqlitePool,
    guest_id: i64,
    file_id: i64,
    transcode: Option<&str>,
) -> Result<(String, i64), ApiError> {
    let now = unix_now();
    sqlx::query("DELETE FROM guest_play_sessions WHERE expires_at <= ?")
        .bind(now)
        .execute(pool)
        .await?;
    let token = auth::random_token(super::GUEST_STREAM_PREFIX)?;
    let expires_at = now + STREAM_LIFETIME;
    sqlx::query(
        "INSERT INTO guest_play_sessions (token_hash, guest_id, file_id, transcode, created_at,
             expires_at)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(auth::token_hash(&token))
    .bind(guest_id)
    .bind(file_id)
    .bind(transcode)
    .bind(now)
    .bind(expires_at)
    .execute(pool)
    .await?;
    sqlx::query(
        "DELETE FROM guest_play_sessions WHERE guest_id = ?1 AND id NOT IN
             (SELECT id FROM guest_play_sessions WHERE guest_id = ?1 ORDER BY id DESC LIMIT ?2)",
    )
    .bind(guest_id)
    .bind(MAX_STREAMS_PER_TOKEN)
    .execute(pool)
    .await?;
    Ok((token, expires_at))
}

/// The file on disk. Refuses anything, such as a symlink, that resolves outside its library,
/// and says so, rather than waiting, when its library isn't responding.
pub(in super::super) async fn resolve(root: &str, rel_path: &str) -> Result<PathBuf, ApiError> {
    let (root, rel_path) = (PathBuf::from(root), rel_path.to_owned());
    let at = root.clone();
    let found = crate::library::health::within(&root, crate::library::health::LIMIT, move || {
        let root = std::fs::canonicalize(&at).ok()?;
        let path = std::fs::canonicalize(root.join(&rel_path));
        Some((root, path, rel_path))
    })
    .await
    .map_err(|down| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, down.saying()))?;
    let Some((root, path, rel_path)) = found else {
        return Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "the library folder can't be reached right now",
        ));
    };
    let not_on_disk = || ApiError::new(StatusCode::NOT_FOUND, "the file is not on disk right now");
    let path = path.map_err(|_| not_on_disk())?;
    if !path.starts_with(&root) {
        tracing::warn!(
            rel_path,
            "refusing to stream a file that resolves outside its library"
        );
        return Err(not_on_disk());
    }
    Ok(path)
}

/// Refuses a stream link for a library file whose library isn't responding, saying so, so a
/// player tells its viewer instead of waiting on the stream.
pub(in super::super) async fn answering(pool: &SqlitePool, file_id: i64) -> Result<(), ApiError> {
    let root: Option<String> = sqlx::query_scalar(
        "SELECT l.path FROM media_files f JOIN libraries l ON l.id = f.library_id WHERE f.id = ?",
    )
    .bind(file_id)
    .fetch_optional(pool)
    .await?;
    match root.and_then(|root| crate::library::health::down_at(std::path::Path::new(&root))) {
        Some(down) => Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            down.saying(),
        )),
        None => Ok(()),
    }
}
