//! The page a way in for watch party guests alone serves (ways_in.rs), and the files it loads.

use crate::ways_in::{Opens, Part};

/// The page a way in for watch party guests alone serves at `/` instead: a guest's page and
/// nothing of the household's.
pub(super) const GUEST_INDEX: &str = include_str!("../../web/guest.html");
/// What a guest's page loads (guest.html and what it imports, `GUEST_INDEX`), the only files a
/// way for guests alone serves (`for_guests`, ways_in.rs); the household's page and its other
/// files are the household's ways' alone.
pub(super) const GUEST_FILES: [&str; 30] = [
    "guest.js",
    "theme.js",
    "icon.svg",
    "app.css",
    "library.css",
    "tools.css",
    "shell.css",
    "player.css",
    "watch.css",
    "hls-1.7.3.mjs",
    "auto-quality.js",
    "conversion-codec.js",
    "guest-invite.js",
    "guest-join.js",
    "guest-party.js",
    "guest-player.js",
    "guest-quality.js",
    "icons.js",
    "lib.js",
    "party-clock.js",
    "party-intent.js",
    "player-choice.js",
    "player-controls.js",
    "player-jump.js",
    "player-keys.js",
    "player-menus.js",
    "player-previews.js",
    "player-state.js",
    "recap-skip.js",
    "skip-buttons.js",
];

/// Whether `path` is one of the files a guest's page loads, which every way in serves.
pub(crate) fn for_guests(path: &str) -> bool {
    path == super::HEADING_FONT_PATH
        || path
            .strip_prefix("/web/")
            .is_some_and(|name| GUEST_FILES.contains(&name))
}

/// The page at `/` for a request through a way that opens `opens`: the household's, or the
/// guests' own through a way for guests alone ([`top_page`]); a guest link's address serves it
/// too.
pub(crate) fn top(opens: Option<Opens>) -> axum::response::Response {
    use axum::response::IntoResponse;
    let page = top_page(opens).unwrap_or(super::INDEX);
    super::file("text/html; charset=utf-8", super::ALWAYS_ASK, page).into_response()
}

/// The page at `/` for a request through a way that opens `opens`: the guests' own through one
/// that opens nothing of the household's; None for the household's page.
pub(super) fn top_page(opens: Option<Opens>) -> Option<&'static str> {
    opens
        .filter(|opens| !opens.has(Part::Account))
        .map(|_| GUEST_INDEX)
}
