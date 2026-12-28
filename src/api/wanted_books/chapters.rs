//! A wanted comic's chapters, before a volume collects them (admins only): from which one on
//! they're wanted, if at all, and whether those Melete downloaded go to the trash once a volume
//! here holds them.

use serde::Deserialize;

use axum::extract::rejection::JsonRejection;

use super::super::errors::bad_request;
use super::*;
use crate::book_release::collected;
use crate::books::naming::Number;

/// The highest chapter a series can be asked for from.
const HIGHEST: f64 = 9999.0;

/// What's wanted of a comic's chapters, and what's known of them.
#[derive(Debug, Serialize)]
pub(super) struct WantedChapters {
    /// From which chapter on; None for none.
    from: Option<String>,
    /// Whether one Melete downloaded goes to the trash once a volume here holds it.
    trash_collected: bool,
    /// The last one release names have shown, once one has.
    seen: Option<i64>,
    /// Those in a comics library, in order.
    in_library: Vec<String>,
    /// The last one the volumes in a comics library hold, when their pages say.
    last_in_volumes: Option<String>,
}

/// A number as people write it: "12", "12.5".
pub(super) fn written(number: f64) -> String {
    let text = number.to_string();
    Number::parse(&text).map_or(text, |n| n.text)
}

fn no_such() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "no such wanted comic")
}

/// `GET /api/v1/wanted/comics/{id}/chapters`.
pub(super) async fn chapters(
    State(pool): State<SqlitePool>,
    Path(id): Path<i64>,
) -> Result<Json<WantedChapters>, ApiError> {
    let row: Option<(String, Option<f64>, bool, Option<i64>)> = sqlx::query_as(
        "SELECT key, chapters_from, trash_collected, chapters_seen FROM wanted_comics WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&pool)
    .await?;
    let Some((key, from, trash_collected, seen)) = row else {
        return Err(no_such());
    };
    let here: Vec<f64> = sqlx::query_scalar(
        "SELECT DISTINCT k.series_order FROM book_series s
         JOIN book_works k ON k.series_id = s.id AND k.chapter
         JOIN book_editions e ON e.work_id = k.id AND e.missing_since IS NULL
         JOIN libraries l ON l.id = e.library_id AND l.kind = 'comics'
         WHERE s.key = ? ORDER BY k.series_order",
    )
    .bind(&key)
    .fetch_all(&pool)
    .await?;
    let last = collected(&pool, &key)
        .await?
        .into_iter()
        .map(|c| c.number)
        .max_by(f64::total_cmp);
    Ok(Json(WantedChapters {
        from: from.map(written),
        trash_collected,
        seen,
        in_library: here.into_iter().map(written).collect(),
        last_in_volumes: last.map(written),
    }))
}

/// What to want of a comic's chapters.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AskedChapters {
    /// From which chapter on; null for none.
    from: Option<String>,
    trash_collected: bool,
}

/// `PUT /api/v1/wanted/comics/{id}/chapters`.
pub(super) async fn want_chapters(
    State(pool): State<SqlitePool>,
    Path(id): Path<i64>,
    asked: Result<Json<AskedChapters>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(asked) = asked.map_err(|err| bad_request(&err.body_text()))?;
    let from = match asked.from.as_deref() {
        None => None,
        Some(text) => match Number::parse(text).filter(|n| n.value <= HIGHEST) {
            Some(number) => Some(number.value),
            None => {
                return Err(bad_request("from is a chapter's number, such as 120"));
            }
        },
    };
    let changed =
        sqlx::query("UPDATE wanted_comics SET chapters_from = ?, trash_collected = ? WHERE id = ?")
            .bind(from)
            .bind(asked.trash_collected)
            .bind(id)
            .execute(&pool)
            .await?
            .rows_affected();
    if changed == 0 {
        return Err(no_such());
    }
    Ok(StatusCode::NO_CONTENT)
}
