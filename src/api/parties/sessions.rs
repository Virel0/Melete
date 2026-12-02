//! Opening, joining and closing a lasting party (`crate::party::sessions`). A session is a
//! watch party, answered and followed as one (`/api/v1/watch-parties`).

use super::*;
use crate::party::sessions;

#[derive(Deserialize)]
pub(super) struct OpenBody {
    /// What to play instead of where the party's history picks up, and from where.
    file_id: Option<i64>,
    #[serde(default)]
    position_ms: i64,
    /// Guests' streams held to this many bits a second; null holds them to nothing more than
    /// everyone's.
    guest_max_bitrate: Option<i64>,
}

/// Opens a party you made, or joins the session it has open.
pub(super) async fn open(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
    Json(body): Json<OpenBody>,
) -> Result<Json<Value>, ApiError> {
    // Not theirs: as if there were no such party, whatever it plays.
    if party::one(&pool, current.user.id, id).await?.is_none() {
        return Err(refused(Refused::NotFound));
    }
    // Already open, opening joins it: only when this account may watch what it plays.
    if let Some(open) = sessions::of(&pool, id).await? {
        require_playable(&pool, &current.access, open.file_id).await?;
    }
    let chosen = match body.file_id {
        Some(file_id) => {
            require_playable(&pool, &current.access, file_id).await?;
            Some(crate::watch_party::State {
                file_id,
                position_ms: body.position_ms,
                playing: false,
            })
        }
        None => None,
    };
    let session = sessions::open(
        &pool,
        (current.user.id, current.token_id),
        id,
        &current.access,
        (chosen, body.guest_max_bitrate),
    )
    .await?
    .map_err(refused)?;
    watch_parties::answer(&pool, current.token_id, session).await
}

/// Joins the session open in a party you're in.
pub(super) async fn join(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let Some(session) = sessions::session_for(&pool, current.user.id, id).await? else {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "that party isn't open; whoever made it opens it",
        ));
    };
    // A party isn't a way round an account's limits, as joining by code isn't.
    require_playable(&pool, &current.access, session.file_id)
        .await
        .map_err(|_| {
            ApiError::new(
                StatusCode::FORBIDDEN,
                "this party plays something your account can't watch",
            )
        })?;
    if !sessions::join(&pool, current.token_id, &session).await? {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "that party just closed; whoever made it opens it again",
        ));
    }
    watch_parties::answer(&pool, current.token_id, session.id).await
}

/// Closes the session of a party you made, for everyone in it.
pub(super) async fn close(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    sessions::close(&pool, current.user.id, id)
        .await?
        .map_err(refused)?;
    Ok(StatusCode::NO_CONTENT)
}
