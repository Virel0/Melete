//! The licence texts of what the web UI serves from `src/web/vendor`, as they ship beside the
//! libraries, and of the font machine-made subtitles are drawn in, for the Licences page
//! (`licences.js`) to show. Open to all, as the libraries are.

use axum::Router;
use axum::http::header;
use axum::response::IntoResponse;
use axum::routing::get;

use super::{ALWAYS_ASK, POLICY};

/// hls.js's `LICENSE`, as its npm release has it.
pub(super) const HLS: &str = include_str!("../../web/vendor/hls.js-LICENSE");
/// JASSUB's licence and those of everything bundled with it, one `==== name version licence`
/// heading each.
pub(super) const JASSUB: &str = include_str!("../../web/vendor/jassub-2.5.21/LICENSES.txt");
/// Bricolage Grotesque's licence (SIL Open Font License 1.1), as its release ships it.
pub(super) const BRICOLAGE: &str =
    include_str!("../../web/vendor/bricolage-grotesque-1.001/OFL.txt");
/// Source Sans 3's licence (SIL Open Font License 1.1), as its release ships it: the font
/// machine-made subtitles are drawn in, which players get with a video's fonts.
pub(super) const SOURCE_SANS: &str = crate::local_ai::subtitles::styled::font::LICENCE;

pub(super) fn routes() -> Router {
    Router::new()
        .route("/web/licences/hls.js.txt", get(|| async { text(HLS) }))
        .route("/web/licences/jassub.txt", get(|| async { text(JASSUB) }))
        .route(
            "/web/licences/bricolage-grotesque.txt",
            get(|| async { text(BRICOLAGE) }),
        )
        .route(
            "/web/licences/source-sans-3.txt",
            get(|| async { text(SOURCE_SANS) }),
        )
}

fn text(body: &'static str) -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (header::CONTENT_SECURITY_POLICY, POLICY),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::CACHE_CONTROL, ALWAYS_ASK),
        ],
        body,
    )
}

#[cfg(test)]
mod tests;
