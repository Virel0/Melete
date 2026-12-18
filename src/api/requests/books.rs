//! Asking for a book, an audiobook or a comic: on a route of its own, so the route apps already
//! use keeps its kinds.

use super::*;
use crate::book_requests::{self, NewBookRequest};

pub(super) async fn create_book(
    State(state): State<RequestState>,
    Extension(current): Extension<CurrentUser>,
    Json(new): Json<NewBookRequest>,
) -> Result<(StatusCode, Json<RequestView>), ApiError> {
    let view = book_requests::create(&state.pool, &current.user, &current.access, new)
        .await?
        .map_err(refused)?;
    Ok((StatusCode::CREATED, Json(view)))
}
