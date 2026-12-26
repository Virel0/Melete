//! Titles you keep out of your stats and yearly recap.

use axum::extract::Path;
use axum::http::StatusCode;

use super::*;
use crate::api::rankings::titles;
use crate::left_out::{add, all, remove};
use crate::rankings::{Kind, Title};

pub(super) async fn list(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
) -> Result<Json<Value>, ApiError> {
    let out = all(&pool, current.user.id).await?;
    let wanted: Vec<Title> = out.iter().map(|(title, _)| *title).collect();
    let known = titles::known(&pool, &current.access, false, &wanted).await?;
    let items: Vec<Value> = out
        .iter()
        .map(|(title, at)| {
            json!({ "kind": title.0, "id": title.1, "title": known.get(title), "left_out_at": at })
        })
        .collect();
    Ok(Json(json!({ "items": items })))
}

pub(super) async fn leave_out(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Path(title): Path<Title>,
) -> Result<StatusCode, ApiError> {
    not_music(title)?;
    if titles::list_of(&pool, &current.access, title)
        .await?
        .is_none()
    {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "no such title"));
    }
    add(&pool, current.user.id, title, crate::db::unix_now()).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Even a title they may no longer see can be let back in.
pub(super) async fn let_in(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Path(title): Path<Title>,
) -> Result<StatusCode, ApiError> {
    not_music(title)?;
    remove(&pool, current.user.id, title).await?;
    Ok(StatusCode::NO_CONTENT)
}

fn not_music((kind, _): Title) -> Result<(), ApiError> {
    if kind == Kind::Album {
        return Err(bad_request("only what's watched or read can be left out"));
    }
    Ok(())
}
