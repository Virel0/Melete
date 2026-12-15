//! The headings' typeface, served by Melete itself: nothing is fetched from anywhere else.

use axum::http::header;
use axum::response::IntoResponse;

use super::{FOREVER, POLICY};

/// The headings' typeface: Bricolage Grotesque 1.001 (OFL-1.1) from its release, its width fixed
/// and cut to Latin letters. Its licence is served beside the others (licences.rs).
pub(super) const HEADING_FONT: &[u8] =
    include_bytes!("../../web/vendor/bricolage-grotesque-1.001/bricolage-grotesque-latin.woff2");
pub(super) const HEADING_FONT_PATH: &str = "/web/fonts/bricolage-grotesque-1.001.woff2";

/// The headings' font: its name carries its version, so it's kept for good.
pub(super) fn font() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "font/woff2"),
            (header::CONTENT_SECURITY_POLICY, POLICY),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, FOREVER),
        ],
        HEADING_FONT,
    )
}
