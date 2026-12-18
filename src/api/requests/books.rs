//! Asking for a book, an audiobook or a comic, and where approved ones go: on routes of their
//! own, so the routes apps already use keep their kinds.

use super::*;
use crate::book_requests::{self, COLOURS, NewBookRequest};

/// The kinds book request defaults are kept for.
const BOOK_KINDS: [&str; 4] = ["books", "audiobooks", "comics", "manga"];

pub(super) async fn create_book(
    State(state): State<RequestState>,
    Extension(current): Extension<CurrentUser>,
    Json(new): Json<NewBookRequest>,
) -> Result<(StatusCode, Json<RequestView>), ApiError> {
    // A series found on MangaUpdates: its page read first (once a week at most), for its
    // volume count, whether it's complete, and its coloured edition.
    if let Some(id) = new.mu_series_id
        && let Some(client) = crate::mangaupdates::shared()
        && crate::settings::mangaupdates(&state.pool).await?
    {
        crate::mangaupdates::refresh(&state.pool, &client, id, crate::db::unix_now()).await?;
    }
    let view = book_requests::create(&state.pool, &current.user, &current.access, new)
        .await?
        .map_err(refused)?;
    Ok((StatusCode::CREATED, Json(view)))
}

/// Where approved books, audiobooks, comics and manga go, and manga's colour when the
/// requester has no preference.
pub(super) async fn book_settings(
    State(state): State<RequestState>,
) -> Result<Json<Value>, ApiError> {
    let set: Vec<(String, Option<i64>, Option<String>)> =
        sqlx::query_as("SELECT kind, library_id, colour FROM book_request_defaults")
            .fetch_all(&state.pool)
            .await?;
    let defaults: Vec<Value> = BOOK_KINDS
        .iter()
        .map(|kind| {
            let row = set.iter().find(|(k, ..)| k == kind);
            json!({
                "kind": kind,
                "library_id": row.and_then(|r| r.1),
                "colour": row.and_then(|r| r.2.clone()),
            })
        })
        .collect();
    Ok(Json(json!({ "defaults": defaults })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BookDefaults {
    pub(super) library_id: Option<i64>,
    /// Manga only.
    pub(super) colour: Option<String>,
}

pub(super) async fn set_book_defaults(
    State(state): State<RequestState>,
    Path(kind): Path<String>,
    Json(body): Json<BookDefaults>,
) -> Result<Json<Value>, ApiError> {
    let bad = |message: String| ApiError::new(StatusCode::BAD_REQUEST, message);
    if !BOOK_KINDS.contains(&kind.as_str()) {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "the kind is books, audiobooks, comics or manga",
        ));
    }
    match body.colour.as_deref() {
        Some(_) if kind != "manga" => return Err(bad("only manga takes a colour".into())),
        Some(colour) if !COLOURS.contains(&colour) => {
            return Err(bad("colour is colour, black_and_white or either".into()));
        }
        _ => {}
    }
    if let Some(id) = body.library_id {
        let library_kind: Option<String> =
            sqlx::query_scalar("SELECT kind FROM libraries WHERE id = ?")
                .bind(id)
                .fetch_optional(&state.pool)
                .await?;
        let wanted = match kind.as_str() {
            "manga" => "comics",
            other => other,
        };
        if library_kind.as_deref() != Some(wanted) {
            return Err(bad(format!("library {id} isn't a {wanted} library")));
        }
    }
    sqlx::query(
        "INSERT INTO book_request_defaults (kind, library_id, colour) VALUES (?, ?, ?)
         ON CONFLICT (kind) DO UPDATE SET library_id = excluded.library_id,
             colour = excluded.colour",
    )
    .bind(&kind)
    .bind(body.library_id)
    .bind(&body.colour)
    .execute(&state.pool)
    .await?;
    Ok(Json(
        json!({ "kind": kind, "library_id": body.library_id, "colour": body.colour }),
    ))
}
