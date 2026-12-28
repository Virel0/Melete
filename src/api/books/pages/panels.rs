//! A comic page's panels, for reading it a panel at a time. Found by rule (see
//! [`crate::books::panels`]) on the page as it's served by default, so asking for them draws
//! nothing the reader wouldn't have drawn, and nothing about a page is kept.

use anyhow::Context as _;
use axum::extract::{Path as UrlPath, State};
use axum::{Extension, Json};
use serde::Serialize;

use super::super::super::ApiError;
use super::super::super::auth::CurrentUser;
use super::{Asked, Pages, STRIP, bounds, draw, edition, not_found, page};
use crate::books::panels::{self, Panel, Reading};

/// A page's panels, placed in the page's own pixels.
#[derive(Debug, Serialize)]
pub(in crate::api::books) struct PagePanels {
    width: u32,
    height: u32,
    /// In reading order; none when the page is read whole.
    panels: Vec<Panel>,
}

/// `GET /api/v1/books/editions/{id}/panels/{file}`: the panels of the page `p000.json` names.
pub(in crate::api::books) async fn panels(
    State(state): State<Pages>,
    Extension(current): Extension<CurrentUser>,
    UrlPath((id, file)): UrlPath<(i64, String)>,
) -> Result<Json<PagePanels>, ApiError> {
    let Some(edition) = edition(&state.pool, &current, id).await? else {
        return Err(not_found());
    };
    let Some(image) = file.strip_suffix(".json").map(|f| format!("{f}.jpg")) else {
        return Err(not_found());
    };
    let Some((image, name, width, height)) = page(&state.pool, &edition, &image).await? else {
        return Err(not_found());
    };
    let whole = |panels| {
        Ok(Json(PagePanels {
            width,
            height,
            panels,
        }))
    };
    // A strip is read by scrolling down it.
    if height >= width.saturating_mul(STRIP) {
        return whole(Vec::new());
    }
    let most = bounds(&Asked::default(), width, height);
    let jpeg = draw::jpeg(&state, &edition, &image, most, async { Ok(Some(name)) }).await?;
    let reading = match edition.direction() {
        "rtl" => Reading::RightToLeft,
        _ => Reading::LeftToRight,
    };
    let _drawing = state.drawing.acquire().await?;
    let found = tokio::task::spawn_blocking(move || found_in(&jpeg, reading, (width, height)))
        .await
        .context("finding a page's panels")??;
    whole(found)
}

/// The panels in a page's `jpeg`, placed on the page at its own size.
fn found_in(
    jpeg: &[u8],
    reading: Reading,
    (width, height): (u32, u32),
) -> anyhow::Result<Vec<Panel>> {
    let page = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg)?.into_luma8();
    let (drawn_width, drawn_height) = page.dimensions();
    Ok(panels::panels(&page, reading)
        .into_iter()
        .map(|p| p.scaled((drawn_width, drawn_height), (width, height)))
        .collect())
}
