//! Titles you keep out of your stats and yearly recap.

use axum::extract::Path;
use axum::http::StatusCode;
use serde::de::IntoDeserializer;
use serde::de::value::{Error as Unknown, StrDeserializer};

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
    Path((kind, id)): Path<(String, i64)>,
) -> Result<StatusCode, ApiError> {
    let title = if kind == "edition" {
        of_edition(&pool, id).await?.ok_or_else(no_such_title)?
    } else {
        let kind: StrDeserializer<'_, Unknown> = kind.as_str().into_deserializer();
        let kind = Kind::deserialize(kind).map_err(|_| bad_request("no such kind of title"))?;
        (kind, id)
    };
    not_music(title)?;
    if titles::list_of(&pool, &current.access, title)
        .await?
        .is_none()
    {
        return Err(no_such_title());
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

/// What an edition counts as in a recap and in rankings: its book, or for a manga or comic in a
/// series, the whole series.
async fn of_edition(pool: &SqlitePool, id: i64) -> sqlx::Result<Option<Title>> {
    let found: Option<(i64, Option<i64>)> = sqlx::query_as(
        "SELECT e.work_id, CASE WHEN l.kind = 'comics' THEN w.series_id END
         FROM book_editions e JOIN book_works w ON w.id = e.work_id
         JOIN libraries l ON l.id = e.library_id WHERE e.id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(found.map(|(work, series)| match series {
        Some(series) => (Kind::BookSeries, series),
        None => (Kind::Book, work),
    }))
}

fn no_such_title() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "no such title")
}

fn not_music((kind, _): Title) -> Result<(), ApiError> {
    if kind == Kind::Album {
        return Err(bad_request("only what's watched or read can be left out"));
    }
    Ok(())
}
