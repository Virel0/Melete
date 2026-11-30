//! Putting collections together (admins only): making, renaming and deleting one in Melete,
//! and adding films and series to it, or series to TMDB's (`crate::collection`).

use axum::routing::{patch, post};

use super::*;
use crate::api::auth::require_admin;
use crate::collection::{self, Refused, Title, Which};

/// The admin routes.
pub(super) fn routes(pool: SqlitePool) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/collections/made", post(create))
        .route(
            "/api/v1/collections/made/{id}",
            patch(rename).delete(remove_made),
        )
        .route(
            "/api/v1/collections/made/{id}/titles",
            post(add_to_made).delete(take_from_made),
        )
        .route(
            "/api/v1/collections/{id}/titles",
            post(add_to_tmdb).delete(take_from_tmdb),
        )
        .route_layer(middleware::from_fn_with_state(auth, require_admin))
        .with_state(pool)
}

fn refused(refused: Refused) -> ApiError {
    match refused {
        Refused::NotFound => ApiError::new(StatusCode::NOT_FOUND, "no such collection"),
        Refused::NoTitle => ApiError::new(
            StatusCode::NOT_FOUND,
            "no such film or series in the library, or in this collection",
        ),
        Refused::Invalid(why) => ApiError::new(StatusCode::BAD_REQUEST, why),
    }
}

#[derive(Deserialize)]
pub(super) struct NameBody {
    name: String,
}

async fn create(
    State(pool): State<SqlitePool>,
    Json(body): Json<NameBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let id = collection::create(&pool, &body.name)
        .await?
        .map_err(refused)?;
    let name = collection::name(&pool, id).await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id, "name": name }))))
}

async fn rename(
    State(pool): State<SqlitePool>,
    Path(id): Path<i64>,
    Json(body): Json<NameBody>,
) -> Result<Json<Value>, ApiError> {
    collection::rename(&pool, id, &body.name)
        .await?
        .map_err(refused)?;
    let name = collection::name(&pool, id).await?;
    Ok(Json(json!({ "id": id, "name": name })))
}

async fn remove_made(
    State(pool): State<SqlitePool>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    collection::delete(&pool, id).await?.map_err(refused)?;
    Ok(StatusCode::NO_CONTENT)
}

/// A film or a series, by its id in the library: one of the two.
#[derive(Deserialize)]
pub(super) struct TitleRef {
    movie_id: Option<i64>,
    series_id: Option<i64>,
}

impl TitleRef {
    fn title(&self) -> Result<Title, ApiError> {
        match (self.movie_id, self.series_id) {
            (Some(id), None) => Ok(Title::Movie(id)),
            (None, Some(id)) => Ok(Title::Series(id)),
            _ => Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                "give movie_id or series_id, one of them",
            )),
        }
    }
}

async fn add(pool: &SqlitePool, which: Which, title: &TitleRef) -> Result<StatusCode, ApiError> {
    collection::add(pool, which, title.title()?)
        .await?
        .map_err(refused)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn take(pool: &SqlitePool, which: Which, title: &TitleRef) -> Result<StatusCode, ApiError> {
    collection::remove(pool, which, title.title()?)
        .await?
        .map_err(refused)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn add_to_made(
    State(pool): State<SqlitePool>,
    Path(id): Path<i64>,
    Json(body): Json<TitleRef>,
) -> Result<StatusCode, ApiError> {
    add(&pool, Which::Made(id), &body).await
}

async fn take_from_made(
    State(pool): State<SqlitePool>,
    Path(id): Path<i64>,
    Query(title): Query<TitleRef>,
) -> Result<StatusCode, ApiError> {
    take(&pool, Which::Made(id), &title).await
}

async fn add_to_tmdb(
    State(pool): State<SqlitePool>,
    Path(id): Path<i64>,
    Json(body): Json<TitleRef>,
) -> Result<StatusCode, ApiError> {
    add(&pool, Which::Tmdb(id), &body).await
}

async fn take_from_tmdb(
    State(pool): State<SqlitePool>,
    Path(id): Path<i64>,
    Query(title): Query<TitleRef>,
) -> Result<StatusCode, ApiError> {
    take(&pool, Which::Tmdb(id), &title).await
}
