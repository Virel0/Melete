//! A person's reading keys: one per e-reader, for KOReader's progress sync and OPDS catalogues
//! ([`crate::auth::ReadingKey`]). Made, listed and revoked only with a full session or key.

use super::*;

#[derive(Deserialize)]
pub(super) struct NewReadingKey {
    /// Which e-reader it's for, e.g. "Kobo".
    pub(super) name: String,
}

/// `GET /api/v1/me/reading-keys`: the caller's reading keys, newest first.
pub(super) async fn list_reading_keys(
    State(state): State<AppState>,
    Extension(current): Extension<CurrentUser>,
) -> Result<Json<Vec<auth::ReadingKey>>, ApiError> {
    Ok(Json(
        auth::reading_keys(&state.pool, current.user.id).await?,
    ))
}

/// `POST /api/v1/me/reading-keys`: makes one. The key is in this response only.
pub(super) async fn make_reading_key(
    State(state): State<AppState>,
    Extension(current): Extension<CurrentUser>,
    Json(body): Json<NewReadingKey>,
) -> Result<Response, ApiError> {
    let name = auth::validate_label(&body.name).map_err(bad_request)?;
    let (made, key) = auth::make_reading_key(&state.pool, current.user.id, name).await?;
    let body = Json(json!({
        "id": made.id,
        "name": made.name,
        "created_at": made.created_at,
        "last_used_at": made.last_used_at,
        "user_name": current.user.username,
        "key": key,
    }));
    // Shown once: no cache along the way may keep it.
    Ok((
        StatusCode::CREATED,
        [(header::CACHE_CONTROL, "no-store")],
        body,
    )
        .into_response())
}

/// `DELETE /api/v1/me/reading-keys/{id}`: revokes one of the caller's; the e-reader using it
/// is refused from its next request.
pub(super) async fn revoke_reading_key(
    State(state): State<AppState>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    if auth::revoke_reading_key(&state.pool, current.user.id, id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::new(StatusCode::NOT_FOUND, "no such reading key"))
    }
}
