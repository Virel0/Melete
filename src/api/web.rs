//! The web UI: one page and its scripts and styles, built into the binary. The
//! page talks to the same API as the apps, signed in by cookie.

use axum::http::header;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Extension, Router};

use crate::ways_in::Opens;

mod font;
mod guests;
mod jassub;
mod licences;

#[cfg(test)]
use font::HEADING_FONT;
use font::{HEADING_FONT_PATH, font};
#[cfg(test)]
use guests::{GUEST_FILES, GUEST_INDEX};
pub(crate) use guests::{for_guests, top};

const INDEX: &str = include_str!("../web/index.html");
mod styles;
use styles::{MORE_STYLES, STYLES};
/// The tab's icon, in the page's ink and brass.
const ICON: &str = include_str!("../web/icon.svg");
/// The page's modules, by the name they're served under in `/web/`.
const MODULES: [(&str, &str); 229] = [
    ("app.js", include_str!("../web/app.js")),
    ("books.js", include_str!("../web/books.js")),
    ("book-reader.js", include_str!("../web/book-reader.js")),
    ("book-pages.js", include_str!("../web/book-pages.js")),
    ("book-text.js", include_str!("../web/book-text.js")),
    ("book-places.js", include_str!("../web/book-places.js")),
    ("shell.js", include_str!("../web/shell.js")),
    ("sides.js", include_str!("../web/sides.js")),
    ("page-parts.js", include_str!("../web/page-parts.js")),
    ("sidebar.js", include_str!("../web/sidebar.js")),
    (
        "manage-services.js",
        include_str!("../web/manage-services.js"),
    ),
    ("manage-parts.js", include_str!("../web/manage-parts.js")),
    (
        "manage-collections.js",
        include_str!("../web/manage-collections.js"),
    ),
    ("indexers.js", include_str!("../web/indexers.js")),
    ("release-try.js", include_str!("../web/release-try.js")),
    ("system-status.js", include_str!("../web/system-status.js")),
    ("system-upkeep.js", include_str!("../web/system-upkeep.js")),
    ("user-keys.js", include_str!("../web/user-keys.js")),
    (
        "library-rescan.js",
        include_str!("../web/library-rescan.js"),
    ),
    (
        "watch-together.js",
        include_str!("../web/watch-together.js"),
    ),
    ("watch-parties.js", include_str!("../web/watch-parties.js")),
    ("party-guests.js", include_str!("../web/party-guests.js")),
    ("library-sweep.js", include_str!("../web/library-sweep.js")),
    ("guest-party.js", include_str!("../web/guest-party.js")),
    ("guest-invite.js", include_str!("../web/guest-invite.js")),
    ("guest-join.js", include_str!("../web/guest-join.js")),
    ("guest.js", include_str!("../web/guest.js")),
    ("icons.js", include_str!("../web/icons.js")),
    ("skip-buttons.js", include_str!("../web/skip-buttons.js")),
    ("guest-quality.js", include_str!("../web/guest-quality.js")),
    ("party-clock.js", include_str!("../web/party-clock.js")),
    ("party-intent.js", include_str!("../web/party-intent.js")),
    ("party-panel.js", include_str!("../web/party-panel.js")),
    ("page-state.js", include_str!("../web/page-state.js")),
    ("cards.js", include_str!("../web/cards.js")),
    ("home.js", include_str!("../web/home.js")),
    ("watch-hero.js", include_str!("../web/watch-hero.js")),
    (
        "watch-hero-trailer.js",
        include_str!("../web/watch-hero-trailer.js"),
    ),
    ("watch-tiles.js", include_str!("../web/watch-tiles.js")),
    ("watch-play.js", include_str!("../web/watch-play.js")),
    ("watch-kind.js", include_str!("../web/watch-kind.js")),
    ("watch-live.js", include_str!("../web/watch-live.js")),
    ("browse.js", include_str!("../web/browse.js")),
    (
        "grid-spotlight.js",
        include_str!("../web/grid-spotlight.js"),
    ),
    ("title-page.js", include_str!("../web/title-page.js")),
    ("title-colour.js", include_str!("../web/title-colour.js")),
    (
        "title-episodes.js",
        include_str!("../web/title-episodes.js"),
    ),
    ("title-more.js", include_str!("../web/title-more.js")),
    ("file-choice.js", include_str!("../web/file-choice.js")),
    ("title-trailer.js", include_str!("../web/title-trailer.js")),
    ("title-order.js", include_str!("../web/title-order.js")),
    ("title-filler.js", include_str!("../web/title-filler.js")),
    ("filler-skip.js", include_str!("../web/filler-skip.js")),
    ("recap-skip.js", include_str!("../web/recap-skip.js")),
    ("title-preview.js", include_str!("../web/title-preview.js")),
    ("people.js", include_str!("../web/people.js")),
    ("lib.js", include_str!("../web/lib.js")),
    ("player.js", include_str!("../web/player.js")),
    (
        "player-progress.js",
        include_str!("../web/player-progress.js"),
    ),
    ("player-choice.js", include_str!("../web/player-choice.js")),
    (
        "conversion-codec.js",
        include_str!("../web/conversion-codec.js"),
    ),
    ("auto-quality.js", include_str!("../web/auto-quality.js")),
    ("player-keys.js", include_str!("../web/player-keys.js")),
    ("player-next.js", include_str!("../web/player-next.js")),
    ("player-chips.js", include_str!("../web/player-chips.js")),
    (
        "player-controls.js",
        include_str!("../web/player-controls.js"),
    ),
    ("player-menus.js", include_str!("../web/player-menus.js")),
    ("player-report.js", include_str!("../web/player-report.js")),
    ("player-jump.js", include_str!("../web/player-jump.js")),
    ("player-ass.js", include_str!("../web/player-ass.js")),
    (
        "player-previews.js",
        include_str!("../web/player-previews.js"),
    ),
    (
        "player-offline.js",
        include_str!("../web/player-offline.js"),
    ),
    (
        "player-subtitle-search.js",
        include_str!("../web/player-subtitle-search.js"),
    ),
    ("player-resume.js", include_str!("../web/player-resume.js")),
    (
        "player-subtitle-size.js",
        include_str!("../web/player-subtitle-size.js"),
    ),
    ("settings.js", include_str!("../web/settings.js")),
    ("account.js", include_str!("../web/account.js")),
    (
        "tunnel-devices.js",
        include_str!("../web/tunnel-devices.js"),
    ),
    ("reading-keys.js", include_str!("../web/reading-keys.js")),
    ("party-tunnel.js", include_str!("../web/party-tunnel.js")),
    ("tunnel-config.js", include_str!("../web/tunnel-config.js")),
    ("tailscale.js", include_str!("../web/tailscale.js")),
    ("tunnel-page.js", include_str!("../web/tunnel-page.js")),
    ("licences.js", include_str!("../web/licences.js")),
    ("two-factor.js", include_str!("../web/two-factor.js")),
    ("sign-in-code.js", include_str!("../web/sign-in-code.js")),
    ("languages.js", include_str!("../web/languages.js")),
    (
        "playback-prefs.js",
        include_str!("../web/playback-prefs.js"),
    ),
    ("favourites.js", include_str!("../web/favourites.js")),
    ("user-access.js", include_str!("../web/user-access.js")),
    ("users.js", include_str!("../web/users.js")),
    ("forms.js", include_str!("../web/forms.js")),
    ("sources.js", include_str!("../web/sources.js")),
    ("sources-arrs.js", include_str!("../web/sources-arrs.js")),
    ("sources-lists.js", include_str!("../web/sources-lists.js")),
    (
        "sources-profiles.js",
        include_str!("../web/sources-profiles.js"),
    ),
    ("wanted-page.js", include_str!("../web/wanted-page.js")),
    ("wanted.js", include_str!("../web/wanted.js")),
    (
        "wanted-missing.js",
        include_str!("../web/wanted-missing.js"),
    ),
    (
        "wanted-downloads.js",
        include_str!("../web/wanted-downloads.js"),
    ),
    (
        "preview-buffer.js",
        include_str!("../web/preview-buffer.js"),
    ),
    (
        "preview-readiness.js",
        include_str!("../web/preview-readiness.js"),
    ),
    ("wanted-rss.js", include_str!("../web/wanted-rss.js")),
    (
        "wanted-set-aside.js",
        include_str!("../web/wanted-set-aside.js"),
    ),
    ("music.js", include_str!("../web/music.js")),
    ("music-list.js", include_str!("../web/music-list.js")),
    ("music-browse.js", include_str!("../web/music-browse.js")),
    (
        "music-collections.js",
        include_str!("../web/music-collections.js"),
    ),
    ("music-flags.js", include_str!("../web/music-flags.js")),
    ("music-hidden.js", include_str!("../web/music-hidden.js")),
    ("music-radio.js", include_str!("../web/music-radio.js")),
    (
        "music-infinity.js",
        include_str!("../web/music-infinity.js"),
    ),
    ("music-replay.js", include_str!("../web/music-replay.js")),
    ("music-actions.js", include_str!("../web/music-actions.js")),
    ("music-info.js", include_str!("../web/music-info.js")),
    ("music-liked.js", include_str!("../web/music-liked.js")),
    (
        "music-album-likes.js",
        include_str!("../web/music-album-likes.js"),
    ),
    ("music-sidebar.js", include_str!("../web/music-sidebar.js")),
    ("music-access.js", include_str!("../web/music-access.js")),
    (
        "music-playlists.js",
        include_str!("../web/music-playlists.js"),
    ),
    (
        "music-playlist.js",
        include_str!("../web/music-playlist.js"),
    ),
    ("picture-file.js", include_str!("../web/picture-file.js")),
    (
        "profile-picture.js",
        include_str!("../web/profile-picture.js"),
    ),
    (
        "music-playlist-pick.js",
        include_str!("../web/music-playlist-pick.js"),
    ),
    ("music-mixes.js", include_str!("../web/music-mixes.js")),
    (
        "music-playlist-folders.js",
        include_str!("../web/music-playlist-folders.js"),
    ),
    (
        "music-playlist-share.js",
        include_str!("../web/music-playlist-share.js"),
    ),
    (
        "music-smart-editor.js",
        include_str!("../web/music-smart-editor.js"),
    ),
    ("music-parts.js", include_str!("../web/music-parts.js")),
    (
        "music-album-menu.js",
        include_str!("../web/music-album-menu.js"),
    ),
    ("music-home.js", include_str!("../web/music-home.js")),
    ("music-jump.js", include_str!("../web/music-jump.js")),
    ("music-play.js", include_str!("../web/music-play.js")),
    ("music-pins.js", include_str!("../web/music-pins.js")),
    ("music-album.js", include_str!("../web/music-album.js")),
    ("music-works.js", include_str!("../web/music-works.js")),
    ("music-player.js", include_str!("../web/music-player.js")),
    ("music-queue.js", include_str!("../web/music-queue.js")),
    ("music-decks.js", include_str!("../web/music-decks.js")),
    (
        "music-handover.js",
        include_str!("../web/music-handover.js"),
    ),
    ("music-mix.js", include_str!("../web/music-mix.js")),
    (
        "music-measures.js",
        include_str!("../web/music-measures.js"),
    ),
    (
        "music-settings.js",
        include_str!("../web/music-settings.js"),
    ),
    ("music-chain.js", include_str!("../web/music-chain.js")),
    ("music-sound.js", include_str!("../web/music-sound.js")),
    (
        "music-sound-fields.js",
        include_str!("../web/music-sound-fields.js"),
    ),
    (
        "music-visualizer.js",
        include_str!("../web/music-visualizer.js"),
    ),
    ("music-extras.js", include_str!("../web/music-extras.js")),
    ("music-saved.js", include_str!("../web/music-saved.js")),
    ("music-pickup.js", include_str!("../web/music-pickup.js")),
    (
        "music-extras-menu.js",
        include_str!("../web/music-extras-menu.js"),
    ),
    (
        "music-controls.js",
        include_str!("../web/music-controls.js"),
    ),
    ("music-bar.js", include_str!("../web/music-bar.js")),
    ("music-panel.js", include_str!("../web/music-panel.js")),
    ("music-lyrics.js", include_str!("../web/music-lyrics.js")),
    (
        "music-lyrics-timing.js",
        include_str!("../web/music-lyrics-timing.js"),
    ),
    ("music-now.js", include_str!("../web/music-now.js")),
    ("music-motion.js", include_str!("../web/music-motion.js")),
    (
        "music-together.js",
        include_str!("../web/music-together.js"),
    ),
    (
        "music-together-tab.js",
        include_str!("../web/music-together-tab.js"),
    ),
    ("wanted-music.js", include_str!("../web/wanted-music.js")),
    ("wanted-songs.js", include_str!("../web/wanted-songs.js")),
    ("wanted-books.js", include_str!("../web/wanted-books.js")),
    ("book-volumes.js", include_str!("../web/book-volumes.js")),
    ("ranking.js", include_str!("../web/ranking.js")),
    ("stats.js", include_str!("../web/stats.js")),
    ("stats-figures.js", include_str!("../web/stats-figures.js")),
    ("stats-parts.js", include_str!("../web/stats-parts.js")),
    ("own-history.js", include_str!("../web/own-history.js")),
    ("history-list.js", include_str!("../web/history-list.js")),
    ("reading-prefs.js", include_str!("../web/reading-prefs.js")),
    ("progress.js", include_str!("../web/progress.js")),
    ("requests.js", include_str!("../web/requests.js")),
    ("requests-row.js", include_str!("../web/requests-row.js")),
    (
        "requests-imports.js",
        include_str!("../web/requests-imports.js"),
    ),
    (
        "requests-import-preview.js",
        include_str!("../web/requests-import-preview.js"),
    ),
    (
        "requests-admin.js",
        include_str!("../web/requests-admin.js"),
    ),
    ("book-asking.js", include_str!("../web/book-asking.js")),
    ("book-defaults.js", include_str!("../web/book-defaults.js")),
    ("search.js", include_str!("../web/search.js")),
    ("trending.js", include_str!("../web/trending.js")),
    ("services.js", include_str!("../web/services.js")),
    (
        "service-fields.js",
        include_str!("../web/service-fields.js"),
    ),
    ("vpn-card.js", include_str!("../web/vpn-card.js")),
    ("new-values.js", include_str!("../web/new-values.js")),
    (
        "certificate-card.js",
        include_str!("../web/certificate-card.js"),
    ),
    ("local-ai-card.js", include_str!("../web/local-ai-card.js")),
    ("ai-settings.js", include_str!("../web/ai-settings.js")),
    ("diagnostics.js", include_str!("../web/diagnostics.js")),
    ("admin.js", include_str!("../web/admin.js")),
    ("manage.js", include_str!("../web/manage.js")),
    (
        "manage-library.js",
        include_str!("../web/manage-library.js"),
    ),
    ("manage-title.js", include_str!("../web/manage-title.js")),
    ("manage-search.js", include_str!("../web/manage-search.js")),
    ("watch-only.js", include_str!("../web/watch-only.js")),
    (
        "manage-history.js",
        include_str!("../web/manage-history.js"),
    ),
    (
        "manage-seasons.js",
        include_str!("../web/manage-seasons.js"),
    ),
    ("season-count.js", include_str!("../web/season-count.js")),
    ("manage-artist.js", include_str!("../web/manage-artist.js")),
    ("manage-album.js", include_str!("../web/manage-album.js")),
    ("manage-want.js", include_str!("../web/manage-want.js")),
    ("manage-order.js", include_str!("../web/manage-order.js")),
    ("manage-select.js", include_str!("../web/manage-select.js")),
    ("manage-add.js", include_str!("../web/manage-add.js")),
    ("manage-find.js", include_str!("../web/manage-find.js")),
    (
        "manage-add-form.js",
        include_str!("../web/manage-add-form.js"),
    ),
    (
        "manage-activity.js",
        include_str!("../web/manage-activity.js"),
    ),
    (
        "manage-make-room.js",
        include_str!("../web/manage-make-room.js"),
    ),
    (
        "manage-make-room-auto.js",
        include_str!("../web/manage-make-room-auto.js"),
    ),
    (
        "manage-settings.js",
        include_str!("../web/manage-settings.js"),
    ),
    ("admin-music.js", include_str!("../web/admin-music.js")),
    (
        "admin-overviews.js",
        include_str!("../web/admin-overviews.js"),
    ),
    ("health.js", include_str!("../web/health.js")),
    ("calendar.js", include_str!("../web/calendar.js")),
    ("palette.js", include_str!("../web/palette.js")),
    ("music-keys.js", include_str!("../web/music-keys.js")),
    ("music-ask.js", include_str!("../web/music-ask.js")),
    (
        "palette-recent.js",
        include_str!("../web/palette-recent.js"),
    ),
    ("theme.js", include_str!("../web/theme.js")),
    ("tab-bar.js", include_str!("../web/tab-bar.js")),
    ("drawn-art.js", include_str!("../web/drawn-art.js")),
    ("attention.js", include_str!("../web/attention.js")),
    ("player-state.js", include_str!("../web/player-state.js")),
    ("guest-player.js", include_str!("../web/guest-player.js")),
    ("appearance.js", include_str!("../web/appearance.js")),
    ("tab-title.js", include_str!("../web/tab-title.js")),
    (
        "profile-editor.js",
        include_str!("../web/profile-editor.js"),
    ),
    ("editor-parts.js", include_str!("../web/editor-parts.js")),
    (
        "condition-editor.js",
        include_str!("../web/condition-editor.js"),
    ),
];
/// hls.js 1.7.3's `dist/hls.light.min.mjs` from its npm release, unchanged (a test checks its
/// SHA-256). Its licence is beside it.
const HLS: &str = include_str!("../web/vendor/hls-1.7.3.mjs");

/// Only Melete's own files, and nothing inline, so text that came from a file name or TMDB
/// can't run as script even if it reached the page as markup. Media may also come from `blob:`
/// URLs, which is how hls.js hands converted video to the player.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; \
     font-src 'self'; media-src 'self' blob:; connect-src 'self'; form-action 'self'; \
     base-uri 'none'; frame-ancestors 'none'";

const JS: &str = "text/javascript; charset=utf-8";
/// Small files on a home network: always ask, so an upgrade shows at once.
const ALWAYS_ASK: &str = "no-cache";
/// A file whose name carries its version never changes.
const FOREVER: &str = "public, max-age=31536000, immutable";

/// The web UI's page, scripts and styles, open to all: the page signs in itself.
pub fn routes() -> Router {
    let mut router = Router::new()
        .route(
            "/",
            get(|opens: Option<Extension<Opens>>| async move { top(opens.map(|Extension(o)| o)) }),
        )
        .route(
            "/web/app.css",
            get(|| async { file("text/css; charset=utf-8", ALWAYS_ASK, STYLES) }),
        )
        .route(
            "/web/icon.svg",
            get(|| async { file("image/svg+xml", ALWAYS_ASK, ICON) }),
        )
        .route(
            "/web/hls-1.7.3.mjs",
            get(|| async { file(JS, FOREVER, HLS) }),
        )
        .route(HEADING_FONT_PATH, get(|| async { font() }));
    for (name, body) in MODULES {
        router = router.route(
            &format!("/web/{name}"),
            get(move || async move { file(JS, ALWAYS_ASK, body) }),
        );
    }
    for (name, body) in MORE_STYLES {
        router = router.route(
            &format!("/web/{name}"),
            get(move || async move { file("text/css; charset=utf-8", ALWAYS_ASK, body) }),
        );
    }
    router.merge(jassub::routes()).merge(licences::routes())
}

fn file(content_type: &'static str, cache: &'static str, body: &'static str) -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CONTENT_SECURITY_POLICY, POLICY),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::CACHE_CONTROL, cache),
        ],
        body,
    )
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use sha2::{Digest, Sha256};
    use tower::ServiceExt;

    use super::*;

    #[tokio::test]
    async fn serves_the_calendar_and_links_it_from_the_top_bar() {
        let request = Request::get("/web/calendar.js")
            .body(Body::empty())
            .unwrap();
        let response = routes().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert!(String::from_utf8_lossy(&body).contains("/calendar?start="));
        assert!(INDEX.contains(r##"href="#/calendar""##));
    }

    #[tokio::test]
    async fn serves_the_diagnostics_module() {
        let request = Request::get("/web/diagnostics.js")
            .body(Body::empty())
            .unwrap();
        let response = routes().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(
            response.headers()[header::CONTENT_TYPE]
                .to_str()
                .unwrap()
                .starts_with("text/javascript")
        );
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert!(String::from_utf8_lossy(&body).contains("/diagnostics?limit="));
    }

    /// The headings' font comes from Melete itself, kept for good (its name carries its
    /// version), and the page's policy lets fonts in from Melete only.
    #[tokio::test]
    async fn serves_the_heading_font_and_lets_in_no_other() {
        let request = Request::get(HEADING_FONT_PATH).body(Body::empty()).unwrap();
        let response = routes().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let headers = response.headers().clone();
        assert_eq!(headers[header::CONTENT_TYPE], "font/woff2");
        assert_eq!(headers[header::CACHE_CONTROL], FOREVER);
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert!(body.starts_with(b"wOF2") && body == HEADING_FONT);
        assert!(STYLES.contains(&format!(
            "src: url(\"{HEADING_FONT_PATH}\") format(\"woff2\");"
        )));
        assert!(POLICY.contains(" font-src 'self';"));
    }

    #[tokio::test]
    async fn serves_the_page_and_its_files_with_a_strict_policy() {
        for (uri, kind, needle) in [
            ("/", "text/html", "/web/app.js"),
            ("/web/app.js", "text/javascript", "web-login"),
            ("/web/page-state.js", "text/javascript", "setSignIn"),
            ("/web/lib.js", "text/javascript", "X-Melete-Web"),
            ("/web/player.js", "text/javascript", "/transcode"),
            (
                "/web/player-keys.js",
                "text/javascript",
                "requestFullscreen",
            ),
            ("/web/player-next.js", "text/javascript", "Up next"),
            ("/web/settings.js", "text/javascript", "/metadata/unmatched"),
            ("/web/forms.js", "text/javascript", "confirmInline"),
            ("/web/sources.js", "text/javascript", "/indexers/presets/"),
            ("/web/sources-arrs.js", "text/javascript", "/import/"),
            ("/web/sources-lists.js", "text/javascript", "/lists/"),
            (
                "/web/sources-profiles.js",
                "text/javascript",
                "/custom-formats/",
            ),
            ("/web/editor-parts.js", "text/javascript", "aria-invalid"),
            (
                "/web/condition-editor.js",
                "text/javascript",
                "release_title",
            ),
            ("/web/wanted-page.js", "text/javascript", "#/wanted"),
            ("/web/wanted.js", "text/javascript", "/releases/"),
            (
                "/web/wanted-missing.js",
                "text/javascript",
                "/missing-searches",
            ),
            (
                "/web/wanted-downloads.js",
                "text/javascript",
                "/downloads/clear-failed",
            ),
            ("/web/wanted-rss.js", "text/javascript", "/rss/sync"),
            ("/web/wanted-set-aside.js", "text/javascript", "/trash/"),
            ("/web/music.js", "text/javascript", "/music/albums"),
            ("/web/music-player.js", "text/javascript", "mediaSession"),
            (
                "/web/wanted-music.js",
                "text/javascript",
                "/artist-searches/",
            ),
            (
                "/web/progress.js",
                "text/javascript",
                "/api/v1/progress/events",
            ),
            ("/web/requests.js", "text/javascript", "/requests/search"),
            ("/web/services.js", "text/javascript", "/settings/services"),
            ("/web/hls-1.7.3.mjs", "text/javascript", "isSupported"),
            ("/web/home.js", "text/javascript", "\"/home\""),
            (
                "/web/watch-hero.js",
                "text/javascript",
                "aria-roledescription",
            ),
            ("/web/watch-kind.js", "text/javascript", "anime=only"),
            ("/web/title-episodes.js", "text/javascript", "/watched"),
            ("/web/title-more.js", "text/javascript", "/extras"),
            ("/web/title-colour.js", "text/javascript", "getImageData"),
            ("/web/player-chips.js", "text/javascript", "aria-pressed"),
            ("/web/title-trailer.js", "text/javascript", "Play trailer"),
            ("/web/browse.js", "text/javascript", "\"exclude\""),
            ("/web/watch.css", "text/css", ".hero"),
            ("/web/app.css", "text/css", "--bg"),
            ("/web/icon.svg", "image/svg+xml", "<svg"),
        ] {
            let request = Request::get(uri).body(Body::empty()).unwrap();
            let response = routes().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{uri}");
            let headers = response.headers();
            assert!(
                headers[header::CONTENT_TYPE]
                    .to_str()
                    .unwrap()
                    .starts_with(kind)
            );
            let policy = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
            assert!(policy.contains("script-src 'self';") && !policy.contains("unsafe"));
            assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
            let body = response.into_body().collect().await.unwrap().to_bytes();
            assert!(String::from_utf8_lossy(&body).contains(needle), "{uri}");
        }
    }

    /// Your requests come in stages, each with its poster, who decided and when, and where an
    /// approved one is coming from; Ask results have their posters too.
    #[test]
    fn requests_say_who_decided_where_they_come_from_and_their_stage() {
        let module = |name: &str| MODULES.iter().find(|(n, _)| *n == name).unwrap().1;
        let row = module("requests-row.js");
        assert!(row.contains(r#"[verb, r.decided_by ? ` by ${r.decided_by}` : null"#));
        assert!(row.contains(r#"["Approved at once""#));
        assert!(row.contains(r#"torrent: "From a torrent", soulseek: "From Soulseek""#));
        assert!(row.contains("[stepBar(r.progress), whence(r.progress)]"));
        assert!(row.contains(r#"{ class: "pictured" },"#) && row.contains("picture(r),"));
        let requests = module("requests.js");
        for stage in [
            "On the way",
            "Waiting for approval",
            "In the library",
            "Declined",
        ] {
            assert!(requests.contains(stage), "{stage}");
        }
        assert!(requests.contains("rows.get(stage(r)).push(requestRow("));
        assert!(requests.contains("picture(c),"));
        // An admin's choice of where it goes sits under the words, not in the poster's frame.
        assert!(
            module("requests-admin.js")
                .contains(r#"row.querySelector(":scope > .art + div").append(choose);"#)
        );
        let css = MORE_STYLES
            .iter()
            .find(|(n, _)| *n == "tools.css")
            .unwrap()
            .1;
        assert!(css.contains(".rows > li.pictured"));
    }

    /// The web UI lists and follows book, audiobook and comic requests by naming every kind
    /// (apps that don't name them never get them), asks for them on their own route, and
    /// Manage has a Books service with the wanted lists, To decide and Where they go.
    #[test]
    fn book_requests_are_asked_for_listed_and_managed() {
        let module = |name: &str| MODULES.iter().find(|(n, _)| *n == name).unwrap().1;
        let asking = module("book-asking.js");
        assert!(asking.contains(
            r#"export const ALL_KINDS = "movie,series,artist,album,song,book,audiobook,comic";"#
        ));
        assert!(asking.contains(r#"api("/requests/books", { method: "POST", body })"#));
        let requests = module("requests.js");
        assert!(requests.contains("/requests?limit=50&kinds=${ALL_KINDS}"));
        assert!(requests.contains("/api/v1/requests/events?kinds=${ALL_KINDS}"));
        assert!(requests.contains("bookAsking(ctx),"));
        let admin = module("requests-admin.js");
        assert!(admin.contains(": `&kinds=${ALL_KINDS}`;"));
        assert!(admin.contains("await bookDefaults(libraries, browsed)"));
        assert!(module("book-defaults.js").contains("/requests/settings/books/${kind}"));
        assert!(module("manage-services.js").contains(r#"key: "books","#));
        assert!(
            module("admin.js").contains(
                "books: { wanted: wantedBooks, comics: wantedComics, decide: toDecideFor"
            )
        );
        let wanted = module("wanted-books.js");
        assert!(
            wanted.contains("/wanted/books/${b.id}") && wanted.contains("/wanted/comics/${c.id}")
        );
        assert!(module("account.js").contains("readingGroup(),"));
        assert!(module("reading-prefs.js").contains(r#"api("/me/reading", { method: "PUT""#));
        // Your viewing and reading history, kept or not, and deleted by yourself.
        assert!(module("own-history.js").contains(r#"api("/me/history", { method: "PUT""#));
        assert!(module("account.js").contains("ownHistoryGroup()"));
    }

    /// Your stats has a page of its own in the account menu, one for each kind, from the stats
    /// routes; a book is left out by the edition those name.
    #[test]
    fn your_stats_are_a_page_for_each_kind_with_titles_left_out_there() {
        let module = |name: &str| MODULES.iter().find(|(n, _)| *n == name).unwrap().1;
        assert!(INDEX.contains(r##"<a href="#/stats">Your stats</a>"##));
        assert!(module("palette.js").contains(r##"name: "Your stats", href: "#/stats""##));
        assert!(module("app.js").contains("return statsPage(id, params, {"));
        let stats = module("stats.js");
        for kind in ["movies", "shows", "anime", "books", "music"] {
            assert!(stats.contains(&format!("  {kind}: {{ name:")), "{kind}");
        }
        for path in [
            "/me/stats/watching",
            "/me/stats/reading",
            "/me/stats/listening",
        ] {
            assert!(stats.contains(path), "{path}");
        }
        assert!(stats.contains("api(`/me/history/left-out/${title.kind}/${title.id}`"));
        assert!(stats.contains(r#"out: { kind: "edition", id: title.edition_id"#));
    }

    /// Each stats page leads to its ranking, which asks one question at a time and keeps
    /// nothing of its own.
    #[test]
    fn each_kind_has_its_ranking_asked_a_question_at_a_time() {
        let module = |name: &str| MODULES.iter().find(|(n, _)| *n == name).unwrap().1;
        assert!(module("stats.js").contains("`#/stats/${about.key}/ranking`"));
        assert!(module("app.js").contains("under ? rankingPage(id, ctx)"));
        let ranking = module("ranking.js");
        for list in ["movies", "shows", "anime", "books", "albums"] {
            assert!(
                ranking.contains(&format!("{{ list: \"{list}\", title:")),
                "{list}"
            );
        }
        assert!(ranking.contains(r#"{ method: "POST", body: { feeling, answers } }"#));
        assert!(ranking.contains("send(b, now.feeling, now.answers.slice(0, -1))"));
    }

    /// A book or audiobook can be found on Open Library from the ask form and asked for as
    /// the work found, by its id.
    #[test]
    fn books_are_found_on_open_library_and_asked_for_by_their_work() {
        let module = |name: &str| MODULES.iter().find(|(n, _)| *n == name).unwrap().1;
        let asking = module("book-asking.js");
        assert!(asking.contains("api(`/requests/search/books?${params}`)"));
        assert!(asking.contains(
            "const body = { kind, title: w.title, author: w.author, ol_work_id: w.ol_work_id };"
        ));
        assert!(asking.contains("Found on Open Library (openlibrary.org)."));
    }

    /// A manga series can be found on MangaUpdates from the ask form and asked for as the
    /// series found, with MangaUpdates credited wherever its data is shown.
    #[test]
    fn manga_are_found_on_mangaupdates_and_credited() {
        let module = |name: &str| MODULES.iter().find(|(n, _)| *n == name).unwrap().1;
        let asking = module("book-asking.js");
        assert!(asking.contains("api(`/requests/search/manga?${new URLSearchParams({ q })}`)"));
        assert!(asking.contains("mu_series_id: s.mu_series_id, manga: true, ...asked"));
        assert!(asking.contains("Series data from MangaUpdates (mangaupdates.com)."));
        assert!(
            module("wanted-books.js").contains("series data from MangaUpdates (mangaupdates.com)")
        );
    }

    #[test]
    fn a_held_book_download_is_imported_anyway_or_called_the_wrong_book() {
        let downloads = module("wanted-downloads.js");
        assert!(downloads.contains("if (d.held) {"));
        assert!(downloads.contains(r#"["Import anyway", "import-anyway","#));
        assert!(downloads.contains(r#"["Wrong book", "wrong-book","#));
        assert!(
            downloads.contains("await api(`/downloads/${d.id}/${path}`, { method: \"POST\" });")
        );
    }

    /// Wanted books and comics share one "Search all missing" run, shown on both pages.
    #[test]
    fn books_and_comics_are_searched_for_together_from_either_page() {
        let wanted = module("wanted-books.js");
        assert!(wanted.contains(
            r#"searchMissing(ctx, "books", runs.find((r) => r.area === "books") ?? null)"#
        ));
        assert!(wanted.contains("books.length ? searchAll(ctx, runs) : null,"));
        assert!(wanted.contains("comics.length ? searchAll(ctx, runs) : null,"));
        assert!(module("wanted-missing.js").contains(r#"noun: "books" }"#));
    }

    /// The appearance chosen in Your account is set before anything is drawn: theme.js is a
    /// plain script ahead of the styles, so it runs before the first paint, and the light palette
    /// follows what it sets rather than a media query it would have to fight.
    #[test]
    fn the_appearance_is_set_before_the_first_paint() {
        let theme = INDEX
            .find(r#"<script src="/web/theme.js"></script>"#)
            .unwrap();
        assert!(theme < INDEX.find(r#"<link rel="stylesheet""#).unwrap());
        assert!(!module("theme.js").contains("import ") && !module("theme.js").contains("export "));
        assert!(module("theme.js").contains("document.documentElement.dataset.theme"));
        assert!(STYLES.contains(":root[data-theme=\"light\"] {"));
        for (name, css) in MORE_STYLES.iter().chain([("app.css", STYLES)].iter()) {
            assert!(!css.contains("prefers-color-scheme"), "{name}");
        }
        // Your account offers the choice; it's kept under the key theme.js reads.
        assert!(module("account.js").contains("appearanceGroup(),"));
        assert!(module("appearance.js").contains("const KEY = \"melete.appearance\";"));
        assert!(module("theme.js").contains("const KEY = \"melete.appearance\";"));
    }

    /// The palette keeps what was typed for a result chosen, offers it while its box is empty,
    /// with Clear; and the tab says the song while music plays.
    #[test]
    fn recent_searches_and_the_song_in_the_tab() {
        let palette = module("palette.js");
        assert!(palette.contains("rememberSearch(pal.input.value);"));
        assert!(palette.contains("const recent = q ? [] : recentSearches()"));
        assert!(palette.contains(r#"name: "Clear recent searches""#));
        let recent = module("palette-recent.js");
        assert!(
            recent.contains("const KEEP = 6;") && recent.contains("localStorage.removeItem(KEY)")
        );
        let tab = module("tab-title.js");
        assert!(tab.contains(r#"document.addEventListener("melete:track""#));
        assert!(tab.contains(r#"[track.title, track.artist].filter(Boolean).join(" – ")"#));
        assert!(module("app.js").contains(r#"import "/web/tab-title.js";"#));
    }

    /// The spotlight beside All shows, All anime, All movies and My List looks a card's title up
    /// with the per-title routes, after the follow delay, one at a time and once each, and only
    /// on screens wide enough to show it.
    #[test]
    fn the_grid_spotlight_looks_titles_up_one_at_a_time_where_it_fits() {
        assert!(module("browse.js").contains("spotlit(v.grid),"));
        assert!(module("favourites.js").contains("[status, spotlit(grid)]"));
        let spot = module("grid-spotlight.js");
        assert!(spot.contains("api(`/${kind}/${id}`)"));
        assert!(spot.contains("if (!looked.has(key))"));
        assert!(spot.contains("if (s.asking || !s.wanted || s.wanted === s.shown) return;"));
        assert!(spot.contains("if (!key || !wide.matches) return;"));
        assert!(spot.contains("const wide = matchMedia(\"(min-width: 75rem)\");"));
        let css = MORE_STYLES
            .iter()
            .find(|(n, _)| *n == "watch.css")
            .unwrap()
            .1;
        assert!(css.contains(".grid-spotlight { display: none; }"));
        assert!(css.contains("@media (min-width: 75rem) {\n  .spotlit {"));
    }

    /// Signing in with a code: offered on the sign-in page, and the secret the page polls with
    /// goes in a request's body to the cookie-issuing poll, never into an address.
    #[test]
    fn the_sign_in_page_offers_a_code_and_polls_with_the_secret_in_the_body() {
        let app = module("app.js");
        assert!(app.contains("\"Sign in with a code\""));
        assert!(app.contains("codeWaiting?.stop();"));
        let code = module("sign-in-code.js");
        assert!(code.contains(
            r#"api("/auth/quick-connect/web-poll", { method: "POST", body: { secret: s.secret } })"#
        ));
        assert!(!code.contains("secret=") && !code.contains("localStorage"));
        assert!(!code.contains("/auth/quick-connect/poll"));
    }

    /// Music's shortcuts work only while Listen has the focus and nothing is being typed or
    /// pressed, the palette offers the player's commands and playlists, and ? lists the keys.
    #[test]
    fn music_keys_work_on_listen_and_the_palette_drives_the_player() {
        let keys = module("music-keys.js");
        assert!(keys.contains(
            r#"target.closest?.("input, select, textarea, button, a, summary, dialog, [contenteditable]")"#
        ));
        assert!(keys.contains(r##"location.hash.startsWith("#/music")"##));
        assert!(keys.contains(r#"if (!found || (!current() && key !== "?")) return;"#));
        for said in [
            "Play or pause",
            "Next track",
            "Shuffle on or off",
            "Like or unlike the track playing",
        ] {
            assert!(keys.contains(said), "{said}");
        }
        assert!(module("app.js").contains(r#"import "/web/music-keys.js";"#));
        let palette = module("palette.js");
        assert!(palette.contains("[...pal.places, ...musicCommands()]"));
        assert!(palette.contains("if (item.run) {"));
        assert!(palette.contains(r#"music("/playlists")"#));
    }

    /// Asking for music by description shows only once `GET /ai` says AI is on, above the Songs
    /// list and in the palette; the phrase goes only to Melete's AI route.
    #[test]
    fn music_is_asked_for_by_description_only_while_ai_is_on() {
        let ask = module("music-ask.js");
        assert!(ask.contains(r#"api("/ai").then((a) => Boolean(a.enabled), () => false)"#));
        assert!(ask.contains(r#""aria-label": "Ask by description", hidden: true"#));
        let shown = ask.find("section.hidden = false;").unwrap();
        assert!(ask[..shown].contains("if (!on || !ctx.current()) return;"));
        assert!(
            ask.contains(r#"api("/ai/music/search", { method: "POST", body: { query: phrase } })"#)
        );
        assert!(
            module("music-browse.js").contains("intro: [songActions(), askSection(ctx, params)],")
        );
        let palette = module("palette.js");
        assert!(palette.contains("if (pal.ai && typed.length >= 3) all.push("));
        assert!(palette.contains("musicAi().then((on) => (pal.ai = on));"));
    }

    /// Songs that sound like the phrase show apart, under "Sounds like", only while `GET /ai`
    /// says search by sound answers, and the phrase goes only to Melete's own route for it;
    /// filters are asked for only while AI features are on.
    #[test]
    fn songs_that_sound_like_a_description_show_apart_only_while_search_by_sound_is_on() {
        let ask = module("music-ask.js");
        assert!(ask.contains(r#"api("/ai").then((a) => Boolean(a.sound_search), () => false)"#));
        assert!(ask.contains(
            r#"api("/ai/music/sound-search", { method: "POST", body: { query: phrase } })"#
        ));
        assert!(ask.contains(r#"h("h3", {}, "Sounds like")"#));
        assert!(ask.contains(r#""aria-label": "Sounds like", hidden: true"#));
        let set = ask.find("soundsOn = sound;").unwrap();
        assert!(ask[..set].contains("if (!on || !ctx.current()) return;"));
        assert!(ask.contains("filtersOn ? askFilters(phrase) : null"));
        assert!(ask.contains("soundsOn ? askSounds(phrase) : null"));
    }

    /// Every icon a module asks for by name, and every player control's panel (drawn as its
    /// name's icon), is one the icon set has: an unknown name draws an empty button.
    #[test]
    fn every_icon_asked_for_is_drawn() {
        let set = module("icons.js");
        let known = |name: &str| {
            set.contains(&format!("  {name}: \"")) || set.contains(&format!("  \"{name}\": \""))
        };
        let mut asked = Vec::new();
        for (file, body) in MODULES {
            for (prefix, end) in [("icon(\"", "\")"), ("{ name: \"", "\", label:")] {
                for (at, _) in body.match_indices(prefix) {
                    let rest = &body[at + prefix.len()..];
                    if let Some(stop) = rest.find(end).filter(|&stop| stop < 30) {
                        asked.push((file, rest[..stop].to_owned()));
                    }
                }
            }
        }
        assert!(
            asked.iter().any(|(_, name)| name == "together"),
            "{asked:?}"
        );
        for (file, name) in asked {
            assert!(
                known(&name),
                "{file} asks for the icon {name:?}, which isn't in the set"
            );
        }
    }

    #[tokio::test]
    async fn a_way_for_guests_alone_gets_the_guests_page_at_the_top() {
        use crate::ways_in::{Opens, Part};
        let page = |opens: Option<Opens>| async move {
            let mut request = Request::get("/").body(Body::empty()).unwrap();
            if let Some(opens) = opens {
                request.extensions_mut().insert(opens);
            }
            let response = routes().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let body = response.into_body().collect().await.unwrap().to_bytes();
            String::from_utf8(body.to_vec()).unwrap()
        };
        let guests = page(Some(Opens(Some(vec![Part::Party])))).await;
        assert!(guests.contains("/web/guest.js"), "{guests}");
        assert!(!guests.contains("/web/app.js") && !guests.contains("Sign out"));
        for household in [
            None,
            Some(Opens(None)),
            Some(Opens(Some(vec![Part::Party, Part::Music]))),
        ] {
            let page = page(household).await;
            assert!(page.contains("/web/app.js") && !page.contains("/web/guest.js"));
        }
        // Like the household's: no inline script or style for the policy to block.
        assert!(!GUEST_INDEX.contains("<style") && !GUEST_INDEX.contains("style="));
        assert!(
            GUEST_INDEX.matches("<script").count() == GUEST_INDEX.matches("<script src=").count()
        );
    }

    /// The files `body` asks for by their place under /web/.
    fn asked_for(body: &str) -> Vec<String> {
        body.match_indices("\"/web/")
            .filter_map(|(at, _)| {
                let rest = &body[at + "\"/web/".len()..];
                rest.find('"').map(|end| rest[..end].to_owned())
            })
            .collect()
    }

    #[test]
    fn a_guests_page_loads_its_own_files_and_nothing_else() {
        // Everything guest.html asks for, and what that asks for in turn: exactly the guests'
        // files, so a way for guests alone serves all their page needs and nothing more.
        let mut reached: Vec<String> = Vec::new();
        let mut todo = asked_for(GUEST_INDEX);
        while let Some(name) = todo.pop() {
            if reached.contains(&name) {
                continue;
            }
            if let Some((_, body)) = MODULES.iter().find(|(n, _)| *n == name) {
                todo.extend(asked_for(body));
            }
            reached.push(name);
        }
        let font = HEADING_FONT_PATH.trim_start_matches("/web/").to_owned();
        reached.retain(|name| *name != font);
        reached.sort();
        let mut listed: Vec<String> = GUEST_FILES.iter().map(|n| (*n).to_owned()).collect();
        listed.sort();
        assert_eq!(reached, listed);
        // Nothing of the household's: its party, invites, music, the household's page.
        for household in [
            "app.js",
            "watch-together.js",
            "party-guests.js",
            "music-player.js",
        ] {
            assert!(!listed.iter().any(|n| n == household), "{household}");
        }
        assert!(for_guests("/web/guest-party.js") && for_guests(HEADING_FONT_PATH));
        assert!(!for_guests("/web/app.js") && !for_guests("/web/guest-party.js/x"));
    }

    #[test]
    fn the_page_has_no_inline_script_or_style() {
        // The policy would block them; this says so before a browser does.
        assert!(!INDEX.contains("<style") && !INDEX.contains("style="));
        assert!(INDEX.matches("<script").count() == INDEX.matches("<script src=").count());
        for (name, body) in MODULES {
            assert!(
                !body.contains("innerHTML") && !body.contains("eval("),
                "{name}"
            );
        }
    }

    /// The top-level arguments of each `replaceChildren(` call in `body`, with the line it's on.
    /// Quoted text is skipped, so a bracket inside a string doesn't count.
    fn replace_children_arguments(body: &str) -> Vec<(usize, String)> {
        let mut found = Vec::new();
        for (at, _) in body.match_indices("replaceChildren(") {
            let line = body[..at].matches('\n').count() + 1;
            let (mut depth, mut quote, mut arg) = (1, None, String::new());
            for c in body[at + "replaceChildren(".len()..].chars() {
                match (quote, c) {
                    (Some(q), c) if c == q => quote = None,
                    (Some(_), _) => {}
                    (None, '"' | '\'' | '`') => quote = Some(c),
                    (None, '(' | '[' | '{') => depth += 1,
                    (None, ')' | ']' | '}') => depth -= 1,
                    (None, ',') if depth == 1 => {
                        found.push((line, std::mem::take(&mut arg)));
                        continue;
                    }
                    _ => {}
                }
                if depth == 0 {
                    break;
                }
                arg.push(c);
            }
            found.push((line, arg));
        }
        found
    }

    #[test]
    fn the_palette_finds_artists_and_songs_and_a_song_opens_its_album() {
        let module = |name: &str| MODULES.iter().find(|(n, _)| *n == name).unwrap().1;
        let palette = module("palette.js");
        assert!(palette.contains("music(`/music/artists?${query}`)"));
        assert!(palette.contains("music(`/music/tracks?${query}&q_in=track&sort=title`)"));
        assert!(palette.contains("#/music/albums/${t.album_id}?track=${t.id}"));
        assert!(module("music.js").contains(r#"albumPage(id, ctx, params.get("track"))"#));
        assert!(module("music-album.js").contains(r#"row.classList.add("found")"#));
        assert!(module("music-album.js").contains(r#"row.querySelector(".track-play")?.focus("#));
    }

    /// A watch party's rules for keeping in step live in party-clock.js alone (its logic is
    /// tested in tests/web): neither player seeks for the party itself, both leave the party's
    /// own seeks unsent, and neither holds the party for a stall after a catch-up seek.
    #[test]
    fn the_party_players_keep_in_step_through_party_clock_alone() {
        let module = |name: &str| MODULES.iter().find(|(n, _)| *n == name).unwrap().1;
        for name in ["watch-together.js", "guest-party.js"] {
            let player = module(name);
            assert!(!player.contains(".currentTime ="), "{name} seeks by itself");
            for call in [
                "watchPlayer(",
                "partySeek(",
                "catchingUp(",
                "placeToSend(",
                "correct(",
            ] {
                assert!(player.contains(call), "{name}: {call}");
            }
        }
        // The household's corrections go to its playback report.
        assert!(module("watch-together.js").contains("player.s.log?.note"));
    }

    #[test]
    fn the_player_has_its_own_controls_over_the_picture() {
        let module = |name: &str| MODULES.iter().find(|(n, _)| *n == name).unwrap().1;
        let player = module("player.js");
        // Melete's controls stand in for the browser's, on the stage, so they go full screen.
        assert!(!player.contains("controls: true"));
        assert!(player.contains("controlBar(s.video, stage, { seek, panels, fullscreen })"));
        assert!(player.contains("controls.stop();") && player.contains("panels.stop();"));
        let controls = module("player-controls.js");
        for label in [
            "\"Play\"",
            "\"Pause\"",
            "\"Mute\"",
            "\"Full screen\"",
            "\"Exit full screen\"",
        ] {
            assert!(controls.contains(label), "{label}");
        }
        // They fade only while playing and idle, and keyboard focus keeps them.
        assert!(controls.contains("const HIDE_AFTER_MS = 3000;"));
        assert!(controls.contains("el.querySelector(\":focus-visible\")"));
        // Each panel is a disclosure: Escape closes it and gives focus back to its button.
        let menus = module("player-menus.js");
        assert!(menus.contains("\"aria-expanded\": \"false\", \"aria-controls\": id"));
        assert!(menus.contains("if (event.key !== \"Escape\") return;"));
        assert!(menus.contains("button.focus();"));
        assert!(menus.contains("document.removeEventListener(\"pointerdown\", outside)"));
        // Fading and moving stop for those who ask for less motion; a phone keeps what fits.
        let css = MORE_STYLES
            .iter()
            .find(|(n, _)| *n == "watch.css")
            .unwrap()
            .1;
        assert!(css.contains(".stage.idle .control-bar { opacity: 0; pointer-events: none; }"));
        assert!(css.contains("  .control-bar, .stage-over { transition: none; }"));
        assert!(css.contains("  .volume, button.control.control-wide { display: none; }"));
    }

    #[test]
    fn full_screen_belongs_to_the_stage_however_it_is_asked_for() {
        let module = |name: &str| MODULES.iter().find(|(n, _)| *n == name).unwrap().1;
        // The video's own button stays off where browsers honour that, a double-click on the
        // picture goes full screen, and the video's own request hands over to the stage.
        assert!(module("player.js").contains(r#"controlslist: "nofullscreen""#));
        assert!(
            module("player.js").contains(r#"addEventListener("fullscreenchange", onFullscreen)"#)
        );
        assert!(
            module("player.js")
                .contains(r#"removeEventListener("fullscreenchange", onFullscreen)"#)
        );
        let keys = module("player-keys.js");
        assert!(keys.contains(r#"video.addEventListener("dblclick""#));
        assert!(keys.contains("stage.requestFullscreen"));
    }

    /// A collection's film that isn't in the library and that nobody asked for can be asked for
    /// from the collection's page, by its TMDB id, as a movie.
    #[test]
    fn a_collections_missing_films_can_be_asked_for() {
        let module = |name: &str| MODULES.iter().find(|(n, _)| *n == name).unwrap().1;
        let people = module("people.js");
        assert!(people.contains(r#"item.state === "requestable" ? askFor(item, state) : null"#));
        assert!(people.contains(r#"body: { kind: "movie", tmdb_id: item.tmdb_id }"#));
        assert!(people.contains("state.textContent = STATES.requested;"));
    }

    #[test]
    fn subtitles_come_in_four_sizes_kept_by_the_browser_for_plain_and_styled_tracks() {
        let module = |name: &str| MODULES.iter().find(|(n, _)| *n == name).unwrap().1;
        assert!(
            module("player.js").contains("sizePicker(s.video, (scale) => scaleStyled(s, scale))")
        );
        let size = module("player-subtitle-size.js");
        for label in ["\"Small\"", "\"Medium\"", "\"Large\"", "\"Extra large\""] {
            assert!(size.contains(label), "{label}");
        }
        // Kept per browser, and a browser with storage turned off still plays.
        assert!(size.contains("try {\n    const kept = localStorage.getItem(KEY);"));
        assert!(size.contains("try {\n    localStorage.setItem(KEY, size.size);"));
        assert!(size.contains("announce(`Subtitle size: ${size.label}`)"));
        // Text tracks through ::cue, styled ones by their styles' font sizes.
        let css = MORE_STYLES
            .iter()
            .find(|(n, _)| *n == "watch.css")
            .unwrap()
            .1;
        assert!(css.contains(r#".stage video[data-subtitle-size="extra-large"]::cue"#));
        assert!(module("player-ass.js").contains("FontSize: style.FontSize * scale"));
    }

    #[test]
    fn cast_and_crew_show_their_pictures_or_initials() {
        let people = module("people.js");
        // Each credit's picture, read as it nears the screen, said by the name beside it.
        assert!(people.contains(r#"src, alt: "", loading: "lazy""#));
        assert!(people.contains("personItem(c.name, c.person_id, c.job, c.profile)"));
        assert!(people.contains("personItem(c.name, c.person_id, c.character, c.profile)"));
        // Initials stand in when there's none, or it can't be read.
        assert!(people.contains("if (!src) return letters();"));
        assert!(people.contains(
            r#"img.addEventListener("error", () => img.replaceWith(letters()), { once: true });"#
        ));
    }

    #[test]
    fn a_tunnel_peers_few_packets_sent_again_never_show_as_none() {
        let page = module("tunnel-page.js");
        assert!(page.contains(r#"share > 0 && share < 0.05 ? "under 0.1""#));
    }

    #[test]
    fn a_title_partway_through_can_be_played_from_the_start() {
        let page = module("title-page.js");
        // Beside a movie's Resume, and a series' Resume of the episode partway through.
        assert!(page.contains("fromStart: playHref(file.id, { movie: m.id }, true)"));
        assert!(page.contains(
            "playHref(going.file_id, { series: s.id, season: going.season, episode: going.episode }, true)"
        ));
        // Hidden unless Play resumes, and labelled with the title.
        assert!(page.contains("restart.hidden = !target?.fromStart;"));
        assert!(page.contains("`From the start: ${title}`"));
    }

    #[test]
    fn previews_start_with_sound_only_when_the_browser_asks_and_may() {
        let module = |name: &str| MODULES.iter().find(|(n, _)| *n == name).unwrap().1;
        let prefs = module("playback-prefs.js");
        assert!(prefs.contains("\"Play previews with sound\""));
        assert!(prefs.contains("Kept by this browser only."));
        // Kept per browser, and off when storage is turned off.
        assert!(
            prefs.contains("try {\n    return localStorage.getItem(PREVIEW_SOUND_KEY) === \"on\";")
        );
        assert!(
            prefs.contains("try {\n    if (on) localStorage.setItem(PREVIEW_SOUND_KEY, \"on\");")
        );
        // Sound only after the page has had a click or a key, and muted when refused anyway.
        let hero = module("watch-hero-trailer.js");
        assert!(
            hero.contains(
                "setMuted(!(previewSound() && navigator.userActivation?.hasBeenActive));"
            )
        );
        assert!(hero.contains("setMuted(true);\n        video.play().catch(() => {});"));
    }

    #[test]
    fn recaps_intros_and_previews_are_passed_over_once_a_play_when_the_user_asks() {
        let module = |name: &str| MODULES.iter().find(|(n, _)| *n == name).unwrap().1;
        let next = module("skip-buttons.js");
        // Credits are never passed over this way; the rest once each.
        assert!(next.contains("[\"Skip credits\", segments?.credits, null],"));
        assert!(next.contains("let skipped = !passedOver;"));
        assert!(next.contains("if (within && auto && !skipped) {\n        skipped = true;"));
        // Off until the user's preference says otherwise, asked once for Skip and Up next.
        assert!(next.contains("auto_skip: false };"));
        assert!(next.contains("(auto = Boolean(prefs.auto_skip))"));
        assert!(module("playback-prefs.js").contains("auto_skip: skipping.input.checked"));
    }

    #[test]
    fn a_recap_follows_the_users_own_way_with_recaps() {
        let module = |name: &str| MODULES.iter().find(|(n, _)| *n == name).unwrap().1;
        let next = module("skip-buttons.js");
        // Decided in recap-skip.js (tested under Node in tests/web/recap-skip.test.mjs), with
        // the user's own way, manual (the default) until it's read or when it can't be; a guest
        // is offered it by hand.
        assert!(next.contains("import { recapAction, recapWay } from \"/web/recap-skip.js\";"));
        assert!(
            next.contains("api(\"/me/playback/recaps\").catch(() => ({ recaps: \"manual\" }))")
        );
        assert!(next.contains("let way = \"manual\";"));
        assert!(!next.contains("[\"Skip recap\", segments?.recap, \"recap\"]"));
        assert!(!module("recap-skip.js").contains("import "));
        let prefs = module("playback-prefs.js");
        assert!(prefs.contains(
            "api(\"/me/playback/recaps\", { method: \"PUT\", body: { recaps: recaps.input.value } })"
        ));
    }

    #[test]
    fn an_opening_new_to_the_user_plays_the_first_time_and_is_then_reported_seen() {
        let module = |name: &str| MODULES.iter().find(|(n, _)| *n == name).unwrap().1;
        let next = module("skip-buttons.js");
        // Never passed over by itself, and Skip still works.
        assert!(next.contains("if (part.new) skipped = true;"));
        assert!(
            next.contains("video.currentTime = part.end_seconds;\n      button.hidden = true;")
        );
        // Reported once playing carried it past its end, not after a seek or a Skip.
        assert!(next.contains("const playing = step > 0 && step < 2;"));
        assert!(next.contains("const crossed = playing && last < end && at >= end;"));
        assert!(
            next.contains("kind && part.new ? playedThrough(part, () => seenPart(fileId, kind))")
        );
        assert!(next.contains(
            "api(`/files/${fileId}/segments/seen`, { method: \"PUT\", body: { kind } })"
        ));
        assert!(module("player.js").contains("skipButtons(s.video, segments, s.fileId)"));
    }

    #[test]
    fn the_player_keeps_what_it_saw_and_sends_it_only_when_asked() {
        let module = |name: &str| MODULES.iter().find(|(n, _)| *n == name).unwrap().1;
        let player = module("player.js");
        assert!(player.contains("s.log = playbackLog(video, Number(fileId));"));
        assert!(player.contains("s.log.note(\"mode\", { mode: next });"));
        assert!(player.contains("s.log.note(\"conversion_error\""));
        assert!(player.contains("reportButton(s.log, s.ctx)"));
        assert!(module("account.js").contains("reportGroup(ctx),"));
        let report = module("player-report.js");
        // A short ring, kept under the server's 64 KiB, posted only from the button.
        assert!(report.contains("const MOST = 200;"));
        assert!(report.contains("if (log.events.length > MOST) log.events.shift();"));
        assert!(report.contains("JSON.stringify(body).length > MOST_BYTES"));
        assert_eq!(report.matches("api(\"/me/diagnostics\"").count(), 1);
        assert!(report.contains("button.addEventListener(\"click\", async () => {"));
        // What kind of conversion error, never its address, which can carry a session.
        assert!(!player.contains("url: data.") && !report.contains("currentSrc"));
        for event in [
            "\"waiting\"",
            "\"stalled\"",
            "\"error\"",
            "\"seek\"",
            "\"subtitles\"",
        ] {
            assert!(report.contains(event), "{event}");
        }
    }

    #[test]
    fn the_hero_wide_tiles_and_grid_cards_wear_a_tiles_badge() {
        // Wide tiles as well as posters, by whether the series is being watched.
        let tiles = module("watch-tiles.js");
        assert!(tiles.contains("const badge = badgeOf(item, watching.has(item.id));"));
        assert!(tiles.contains("wideTile(item, playsAt(item), badge)"));
        // The hero, at the end of its facts.
        let hero = module("watch-hero.js");
        assert!(hero.contains("const badge = badgeOf(item, watching.has(item.id));"));
        assert!(hero.contains(r#"h("li", { class: "hero-badge" }, badge)"#));
        // The grids of all shows, anime and movies, which know the series being watched from
        // their page's home; list items don't say their kind, so it's added.
        let browse = module("browse.js");
        assert!(browse.contains(
            r#"badgeOf({ ...item, kind: kind === "movies" ? "movie" : "series" }, kind === "series" && watching.has(item.id))"#
        ));
        assert!(
            module("watch-kind.js")
                .contains("everything(page, params, gen, { genres, libraries, ai, watching })")
        );
        assert!(module("cards.js").contains("export function titleCard(kind, item, badge = null)"));
    }

    #[test]
    fn a_title_pages_header_plays_its_preview_by_the_heros_rules() {
        // The hero's own player, so its rules hold: the setting, the home network, reduced
        // motion, muted with Unmute and Stop.
        let preview = module("title-preview.js");
        assert!(
            preview.contains(r#"const trailer = heroTrailer(header.querySelector(".hero-art"));"#)
        );
        // The trailer only when it's sharp enough to stand in for the title.
        assert!(
            preview
                .contains("const needed = Math.min(1080, own.length ? Math.max(...own) : 1080);")
        );
        assert!(preview.contains("return tall >= needed ? trailer.id : null;"));
        // Only while the header is in view, and gone with the page.
        assert!(preview.contains("else trailer.stop();"));
        assert!(preview.contains("seen.disconnect();\n    trailer.close();"));
        // Closing it, as leaving a page does, lets go of what it listened to.
        let player = module("watch-hero-trailer.js");
        assert!(player.contains(r#"removeEventListener("visibilitychange", hidden);"#));
        assert!(module("watch-hero.js").contains("p.trailer.close();"));
        let page = module("title-page.js");
        assert_eq!(
            page.matches("leaving.push(headerPreview(head.el, item, ")
                .count(),
            2
        );
    }

    #[test]
    fn watch_pages_follow_the_library_and_my_list_live() {
        // One stream, its kinds' first values only saying where things stand (unless first heard
        // well after connecting), closed on leaving.
        let live = module("watch-live.js");
        assert!(live.contains(r#"source = new EventSource("/api/v1/events");"#));
        assert!(live.contains(r#"for (const kind of ["library", "favourites"])"#));
        assert!(live.contains(
            "const changed = before === undefined ? Date.now() - opened > FIRST_MS : before !== version;"
        ));
        assert!(live.contains("source?.close();"));
        // Redrawn in place: the focus and each row's sideways scroll stay.
        assert!(live.contains("again?.focus({ preventScroll: true });"));
        assert!(live.contains("if (left) shelf.scrollLeft = left;"));
        for page in ["home.js", "watch-kind.js", "favourites.js"] {
            assert!(module(page).contains("followWatch(gen, {"), "{page}");
        }
        assert!(module("browse.js").contains("follow?.(() => reload(v, { quietly: true })"));
        // My List's own Remove and Undo aren't undone by their echo.
        assert!(
            module("favourites.js")
                .contains("if (again && drawn && sameList(drawn, next)) return;")
        );
    }

    #[test]
    fn home_draws_its_saved_copy_first_and_forgets_it_with_the_session() {
        let home = module("home.js");
        // Kept under the user's id, read and written with storage allowed to fail.
        assert!(home.contains(r#"const SAVED = "melete.home.";"#));
        assert!(
            home.contains("return JSON.parse(localStorage.getItem(SAVED + user) ?? \"null\");")
        );
        assert!(home.contains("localStorage.setItem(SAVED + user, JSON.stringify(answer));"));
        assert_eq!(home.matches("  } catch {\n").count(), 3);
        // Drawn first; a failed refresh leaves it up.
        assert!(home.contains("if (saved) draw(page, saved);"));
        assert!(home.contains("if (!saved) show(\"Home\", h(\"h1\", {}, \"Home\"), failed("));
        // Every saved copy goes whenever the sign-in form comes back: signing out, an ended
        // session, or opening the page signed out.
        let app = module("app.js");
        assert!(app.contains("  stopShell();\n  // The next to sign in here may be someone else.\n  forgetSavedHomes();"));
        assert!(app.contains("if (!kind) return home(gen, me.id);"));
    }

    #[test]
    fn picking_up_starts_as_many_seconds_early_as_the_browser_keeps() {
        let module = |name: &str| MODULES.iter().find(|(n, _)| *n == name).unwrap().1;
        assert!(module("player.js").contains("const start = startAt(play, restart);"));
        let resume = module("player-resume.js");
        // Never before the start, and nothing taken off when starting over.
        assert!(resume.contains("if (restart || !(play.resume_seconds > 0)) return 0;"));
        assert!(resume.contains("Math.max(play.resume_seconds - resumeEarlier(), 0)"));
        let prefs = module("playback-prefs.js");
        for label in [
            "\"Where I stopped\"",
            "\"5 seconds earlier\"",
            "\"30 seconds earlier\"",
        ] {
            assert!(prefs.contains(label), "{label}");
        }
        // Kept per browser, and a browser with storage turned off picks up where it stopped.
        assert!(
            prefs.contains("try {\n    const kept = Number(localStorage.getItem(RESUME_KEY));")
        );
        assert!(prefs.contains("try {\n    localStorage.setItem(RESUME_KEY, String(seconds));"));
        assert!(prefs.contains("Kept by this browser only."));
    }

    #[test]
    fn a_conversion_is_hevc_or_av1_only_where_it_gains_and_falls_back_once() {
        // The choice itself is tested under Node (tests/web/conversion-codec.test.mjs); here,
        // that the players use it and leave playing as it is, or copied, alone.
        let module = |name: &str| MODULES.iter().find(|(n, _)| *n == name).unwrap().1;
        let choice = module("player-choice.js");
        assert!(choice.contains("if (mode.video_codec !== \"h264\") return { mode, why: null };"));
        assert!(choice.contains("if (choice.fallback || !info.media) return"));
        assert!(choice.contains("hdrDisplay: matchMedia(\"(dynamic-range: high)\").matches,"));
        let player = module("player.js");
        assert!(player.contains(
            "s.choice.decoders = await conversionDecoders(info);\n  await load(s, start);"
        ));
        assert!(player.contains("const { mode: next, why } = chooseWithWhy(s.info, s.choice);"));
        assert!(player.contains("s.log.note(\"codec\", { video_codec: next.video_codec, why });"));
        // A fatal hls.js error or a media error on HEVC or AV1: H.264, once.
        assert!(player.contains("if (data.fatal && !toH264(s, data.details)) failed(s,"));
        assert!(player.contains("if (toH264(s, `media error"));
        assert!(choice.contains("s.choice.onlyH264 = true;\n  reload();"));
        // Guests choose the same way, under the party's cap.
        let guest = module("guest-party.js");
        assert!(guest.contains("decoders, onlyH264: g.onlyH264, cap: p?.max_bitrate });"));
        assert!(guest.contains("g.hls.on(Hls.Events.ERROR, (_, data) => data.fatal && toH264());"));
        assert!(guest.contains("g.video.addEventListener(\"error\", toH264);"));
    }

    #[test]
    fn a_quality_limit_kept_by_the_browser_converts_a_file_over_it() {
        let module = |name: &str| MODULES.iter().find(|(n, _)| *n == name).unwrap().1;
        let menus = module("player-menus.js");
        let player = module("player.js");
        for label in ["\"Original\"", "\"Up to 40 Mbps\"", "\"Up to 3 Mbps\""] {
            assert!(menus.contains(label), "{label}");
        }
        // Kept per browser, and a browser with storage turned off still plays.
        assert!(menus.contains("try {\n    const kept = localStorage.getItem(QUALITY_KEY);"));
        assert!(
            menus.contains("try {\n    if (bits === AUTO) localStorage.removeItem(QUALITY_KEY);")
        );
        // Auto is offered first and is what plays when nothing is kept, or storage is off; Original
        // is kept as such (auto-quality.js, tested under Node in tests/web/auto-quality.test.mjs).
        assert!(menus.contains(
            "  { bits: AUTO, label: \"Auto\" },\n  { bits: null, label: \"Original\" },"
        ));
        assert!(menus.contains("?? AUTO;\n  } catch {\n    return AUTO;\n  }"));
        assert!(menus.contains("bits === null ? \"original\" : String(bits)"));
        assert!(player.contains("s.state = stateCard(s, { lowered: () => s.auto.stalled(),"));
        let guest = module("guest-party.js");
        assert!(guest.contains("const AUTO_RUNGS = QUALITIES.map(([bits]) => bits)"));
        assert!(guest.contains("guestStage(g.video, answer.party.title, () => g.auto?.stalled())"));
        assert!(player.contains("quality: keptQuality()"));
        assert!(player.contains("qualityPicker(s.choice.quality, requality)"));
        // Over the viewer's limit the video is converted, held to it less the sound's share; the
        // way in's own limit still counts.
        let choice = module("player-choice.js");
        assert!(choice.contains("...(held && codec !== \"copy\" ? { max_bitrate: held } : {}),"));
        assert!(
            choice.contains("overLimit(info, info.max_bitrate) || held) return request(\"h264\")")
        );
        assert!(choice.contains("Math.max(quality - AUDIO_ALLOWANCE, 100_000)"));
    }

    #[test]
    fn each_jump_shows_how_far_it_went_and_adds_up() {
        let module = |name: &str| MODULES.iter().find(|(n, _)| *n == name).unwrap().1;
        // The buttons and the keys jump the same way, so both show it.
        let controls = module("player-controls.js");
        assert!(
            controls.contains("() => jump(video, -STEP)")
                && controls.contains("() => jump(video, STEP)")
        );
        assert!(
            controls.contains("const flash = jumpFlash(video);")
                && controls.contains("flash.stop();")
        );
        assert!(module("player-keys.js").contains("const by = (seconds) => jump(video, seconds);"));
        let flash = module("player-jump.js");
        // A run adds up, said once to screen readers when it settles; the picture's flash is
        // hidden from them. Reduced motion keeps the flash and drops its animation.
        assert!(flash.contains("total += seconds;"));
        assert!(flash.contains(
            "announce(`${total > 0 ? \"Forward\" : \"Back\"} ${Math.abs(total)} seconds`)"
        ));
        assert!(flash.contains("\"aria-hidden\": \"true\""));
        assert!(flash.contains("if (!stillness.matches) el.animate("));
    }

    #[test]
    fn a_tile_shown_in_the_hero_plays_its_preview_there() {
        // Picks and tiles alike go through the hero's preview player, with its rules.
        let hero = module("watch-hero.js");
        assert!(hero.contains("  aimPlay(p, item);\n  // Its preview"));
        assert!(
            hero.contains("  if (p.inView) p.trailer.show(item);\n  else p.trailer.stop();\n}")
        );
        assert!(!hero.contains("p.picks.includes(item)"));
        // Only while the hero can be seen, so a tile low on the page plays nothing off screen.
        assert!(hero.contains("if (!p.inView) p.trailer.stop();"));
        assert!(hero.contains("seen.disconnect();"));
        let player = module("watch-hero-trailer.js");
        assert!(player.contains("if (stillness.matches || document.hidden || prefs.hero_trailers === \"off\") return false;"));
        assert!(player.contains("if (!home) return null;"));
    }

    #[test]
    fn no_module_hands_replace_children_a_null() {
        // The DOM writes a null given to replaceChildren as the text "null", unlike the page's
        // own `h` and `append`, which leave it out.
        let mut nullable = Vec::new();
        for (name, body) in MODULES {
            for (line, arg) in replace_children_arguments(body) {
                let arg = arg.trim();
                if arg == "null" || arg.ends_with(": null") || arg.ends_with("?? null") {
                    nullable.push(format!("{name}:{line}"));
                }
            }
        }
        assert!(nullable.is_empty(), "{nullable:?}");
        // The scan itself sees a nullable argument where there is one.
        let sample = r#"nav.replaceChildren(a ? h("a", {}, "(") : null, b);"#;
        let args = replace_children_arguments(sample);
        assert_eq!(args.len(), 2);
        assert!(args[0].1.ends_with(": null"));
    }

    /// Of `dist/hls.light.min.mjs` in https://registry.npmjs.org/hls.js/-/hls.js-1.7.3.tgz, whose
    /// sha512 matched the registry's when it was vendored.
    const HLS_SHA256: &str = "c60e98c83e5b2ce6875ea6ca27e51f63b7a6f00e9d9b64b588c92261bd69d439";

    #[test]
    fn hls_js_is_the_release_it_says_it_is() {
        let digest = Sha256::digest(HLS.as_bytes());
        let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, HLS_SHA256, "src/web/vendor/hls-1.7.3.mjs changed");
        assert!(!HLS.contains("eval(") && !HLS.contains("new Function"));
    }

    /// The search page asks TMDB for titles not in the library only once discovery says it's
    /// on, and the palette's last result leads there.
    #[test]
    fn search_asks_tmdb_only_while_discovery_is_on() {
        let module = |name: &str| MODULES.iter().find(|(n, _)| *n == name).unwrap().1;
        let search = module("search.js");
        let status = search.find("api(\"/discover/status\")").unwrap();
        let gate = search
            .find("v.discovery && q.length >= 2 ? findOutside")
            .unwrap();
        let tmdb = search.find("/discover/search?").unwrap();
        assert!(status < gate && search.contains("discovery: false,"));
        assert!(tmdb > search.find("async function findOutside").unwrap());
        assert_eq!(search.matches("/discover/search").count(), 1);
        assert!(search.contains("candidateRow(ctx, candidate(d))"));
        assert!(module("requests.js").contains("export function candidateRow"));
        assert!(module("palette.js").contains("#/search?${new URLSearchParams({ q: typed })}"));
        assert!(module("app.js").contains("searchPage(params, gen)"));
    }

    /// Trending is asked for only once discovery says it's on (the page's own answer, or
    /// /discover/status), on the search page before anything is typed and on the Ask page.
    #[test]
    fn trending_is_asked_for_only_while_discovery_is_on() {
        let module = |name: &str| MODULES.iter().find(|(n, _)| *n == name).unwrap().1;
        let trending = module("trending.js");
        let status = trending
            .find("known ?? (await api(\"/discover/status\")).on")
            .unwrap();
        let gate = trending.find("if (!on) return;").unwrap();
        let chart = trending.find("/discover/trending?").unwrap();
        assert!(status < gate && gate < chart);
        assert!(trending.contains("body: { kind: item.kind, tmdb_id: item.tmdb_id }"));
        let search = module("search.js");
        assert!(search.contains("if (v.discovery) v.start.append(trendingSection("));
        assert!(search.contains("v.start.hidden = Boolean(q);"));
        assert!(module("requests.js").contains("trendingSection(ctx, { id: \"ask-trending\""));
    }

    #[tokio::test]
    async fn serves_the_admin_shell_and_the_command_palette() {
        for (uri, needle) in [
            ("/web/admin.js", "#/admin/"),
            ("/web/admin-music.js", "/wanted/artists/follows"),
            ("/web/admin-overviews.js", "/requests/settings"),
            ("/web/health.js", "/admin/health"),
            ("/web/palette.js", "showModal"),
        ] {
            let request = Request::get(uri).body(Body::empty()).unwrap();
            let response = routes().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{uri}");
            assert!(
                response.headers()[header::CONTENT_TYPE]
                    .to_str()
                    .unwrap()
                    .starts_with("text/javascript")
            );
            let body = response.into_body().collect().await.unwrap().to_bytes();
            assert!(String::from_utf8_lossy(&body).contains(needle), "{uri}");
        }
    }

    #[tokio::test]
    async fn serves_the_indexers_pages() {
        for (uri, needle) in [
            (
                "/web/manage-services.js",
                r#"{ key: "soulseek", name: "Soulseek" }"#,
            ),
            ("/web/manage-services.js", r#"moved: { overview: "list" }"#),
            (
                "/web/indexers.js",
                r#"["Name", "Kind", "Used by", "On", "Proxy", "Last result", ""]"#,
            ),
            ("/web/indexers.js", "It must share nothing."),
            ("/web/manage-parts.js", r#"role: "switch""#),
            ("/web/release-try.js", "/releases/parse?"),
            ("/web/services.js", "#/admin/indexers/soulseek"),
        ] {
            let request = Request::get(uri).body(Body::empty()).unwrap();
            let response = routes().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{uri}");
            let body = response.into_body().collect().await.unwrap().to_bytes();
            assert!(
                String::from_utf8_lossy(&body).contains(needle),
                "{uri}: {needle}"
            );
        }
    }

    #[tokio::test]
    async fn serves_the_system_pages() {
        for (uri, needle) in [
            (
                "/web/manage-services.js",
                r#"moved: { overview: "status" }"#,
            ),
            (
                "/web/manage-services.js",
                r#"{ key: "downloading", name: "Downloading" }"#,
            ),
            ("/web/system-status.js", "/admin/system/disk"),
            ("/web/system-upkeep.js", "/admin/system/tasks/${t.name}/run"),
            ("/web/system-upkeep.js", "/admin/system/backups"),
            ("/web/system-upkeep.js", "melete.db-wal"),
            ("/web/user-keys.js", "/users/${u.id}/keys"),
            ("/web/watch-together.js", "/watch-parties"),
            ("/web/guest-party.js", "/party/join"),
            ("/web/party-clock.js", "playbackRate"),
            ("/web/party-guests.js", "/invites"),
            ("/web/library-rescan.js", "/rescan"),
            ("/web/library-sweep.js", "/scan-and-search"),
            ("/web/services.js", "#/admin/system/downloading"),
        ] {
            let request = Request::get(uri).body(Body::empty()).unwrap();
            let response = routes().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{uri}");
            let body = response.into_body().collect().await.unwrap().to_bytes();
            assert!(
                String::from_utf8_lossy(&body).contains(needle),
                "{uri}: {needle}"
            );
        }
    }

    /// Outside services and Features list theirs group by group, each line a link to the
    /// service's own page, where what leaves the server is folded away; links about one service
    /// go to its page, and the palette finds each by name.
    #[tokio::test]
    async fn serves_the_services_and_features_pages_with_a_page_each() {
        for (uri, needle) in [
            (
                "/web/manage-services.js",
                r#"{ key: "features", name: "Features" }"#,
            ),
            ("/web/admin.js", "features,"),
            ("/web/admin.js", "const id = parts[3];"),
            (
                "/web/services.js",
                "`#/admin/system/${s.page}/${s.needs ?? s.key}`",
            ),
            ("/web/services.js", "groups.at(-1)?.name !== s.group"),
            ("/web/services.js", r#""What leaves the server""#),
            ("/web/services.js", "`${on} of ${listed.length} on.`"),
            ("/web/services.js", r#"from "/web/service-fields.js""#),
            (
                "/web/service-fields.js",
                "export function input(service, f)",
            ),
            (
                "/web/health.js",
                r##"tmdb_off: () => "#/admin/system/services/tmdb""##,
            ),
            ("/web/palette.js", "href: serviceHref(s)"),
            ("/web/palette.js", r##"href: "#/admin/system/features""##),
            ("/web/tools.css", ".service-row"),
            (
                "/web/services.js",
                r#"class: "service-go", "aria-hidden": "true""#,
            ),
            ("/web/tools.css", ".service-row:focus-visible"),
        ] {
            let request = Request::get(uri).body(Body::empty()).unwrap();
            let response = routes().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{uri}");
            let body = response.into_body().collect().await.unwrap().to_bytes();
            assert!(
                String::from_utf8_lossy(&body).contains(needle),
                "{uri}: {needle}"
            );
        }
    }

    #[tokio::test]
    async fn serves_the_tunnel_page_and_lists_it_under_system() {
        for (uri, needle) in [
            (
                "/web/manage-services.js",
                r#"{ key: "tunnel", name: "Tunnel" }"#,
            ),
            ("/web/admin.js", "tunnel: tunnelPage"),
            ("/web/tunnel-page.js", "/tunnel/peers/${row.p.address}"),
            ("/web/tunnel-page.js", "visibilitychange"),
            ("/web/tunnel-page.js", "confirmInline"),
        ] {
            let request = Request::get(uri).body(Body::empty()).unwrap();
            let response = routes().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{uri}");
            let body = response.into_body().collect().await.unwrap().to_bytes();
            assert!(
                String::from_utf8_lossy(&body).contains(needle),
                "{uri}: {needle}"
            );
        }
    }

    #[tokio::test]
    async fn serves_the_shell_and_the_pieces_pages_share() {
        for (uri, needle) in [
            ("/web/shell.js", "sessionStorage"),
            ("/web/sides.js", "export function sideOf"),
            ("/web/page-parts.js", "aria-busy"),
            ("/web/sidebar.js", "showModal"),
            ("/web/manage-services.js", r#"key: "anime""#),
            ("/web/shell.css", ".state-missing .mark"),
        ] {
            let request = Request::get(uri).body(Body::empty()).unwrap();
            let response = routes().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{uri}");
            let body = response.into_body().collect().await.unwrap().to_bytes();
            assert!(String::from_utf8_lossy(&body).contains(needle), "{uri}");
        }
    }

    #[tokio::test]
    async fn serves_each_manage_services_library() {
        for (uri, needle) in [
            ("/web/manage.js", "export const MANAGE"),
            ("/web/manage-parts.js", "/manage/anime"),
            ("/web/manage-library.js", "cutoff_unmet"),
            ("/web/manage-services.js", r#"key: "library""#),
            ("/web/manage.css", ".library-grid"),
            ("/web/manage-title.js", "Fix match"),
            ("/web/manage-search.js", "/releases/"),
            ("/web/manage-history.js", "/searches"),
            ("/web/manage-seasons.js", "/episodes/"),
            ("/web/manage-artist.js", "monitor_new"),
            ("/web/manage-album.js", "track_list"),
            ("/web/manage-want.js", "As Where they go says"),
            ("/web/manage-title.js", "/web/manage-want.js"),
            ("/web/manage-artist.js", "/web/manage-want.js"),
            ("/web/manage-album.js", "/web/manage-want.js"),
            ("/web/manage-select.js", "/selection"),
            ("/web/manage-library.js", "all: () => selectAll(v)"),
            ("/web/manage-find.js", "/requests/search"),
            ("/web/manage-find.js", r#"["song", "Songs"]"#),
            ("/web/manage-find.js", "/requests/soulseek"),
            ("/web/manage-add-form.js", "find-add"),
            ("/web/manage-activity.js", "/manage/anime"),
            ("/web/manage-settings.js", "How files are handled"),
        ] {
            let request = Request::get(uri).body(Body::empty()).unwrap();
            let response = routes().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{uri}");
            let body = response.into_body().collect().await.unwrap().to_bytes();
            assert!(String::from_utf8_lossy(&body).contains(needle), "{uri}");
        }
        assert!(INDEX.contains(r#"<link rel="stylesheet" href="/web/manage.css">"#));
    }

    /// A series' episode order: said on its page, with the suggested group's Use this order for
    /// admins, and chosen under Episode order on its Manage page.
    #[tokio::test]
    async fn serves_the_episode_order_controls() {
        for (uri, needle) in [
            ("/web/title-order.js", "Use this order"),
            ("/web/title-order.js", "/order`"),
            ("/web/title-page.js", "/web/title-order.js"),
            ("/web/manage-order.js", "/orders`"),
            ("/web/manage-order.js", "group_id: picked || null"),
            ("/web/manage-title.js", "Episode order…"),
            ("/web/manage-history.js", "reordered:"),
            ("/web/manage.css", ".order-box .choices"),
        ] {
            let request = Request::get(uri).body(Body::empty()).unwrap();
            let response = routes().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{uri}");
            let body = response.into_body().collect().await.unwrap().to_bytes();
            assert!(
                String::from_utf8_lossy(&body).contains(needle),
                "{uri}: {needle}"
            );
        }
    }

    /// Add new looks for songs on Soulseek while slskd is set up, only once typing has stopped
    /// for longer than MusicBrainz's pause and for three letters or more, and ranks its songs
    /// with MusicBrainz's by the server's closeness, each row saying where it's from.
    #[tokio::test]
    async fn add_new_mixes_soulseeks_songs_with_musicbrainzs_by_closeness() {
        for (uri, needle) in [
            ("/web/manage-find.js", r#"s.key === "slskd" && s.on"#),
            ("/web/manage-find.js", "const SEEK_PAUSE_MS = 1200;"),
            ("/web/manage-find.js", "const SEEK_FEWEST = 3;"),
            ("/web/manage-find.js", "/requests/soulseek/candidates"),
            ("/web/manage-find.js", "if (v.q.value.trim() !== words) {"),
            (
                "/web/manage-find.js",
                "[...found, ...heard].sort((a, b) => b.closeness - a.closeness)",
            ),
            (
                "/web/manage-add-form.js",
                r#"h("span", { class: "badge" }, c.source)"#,
            ),
        ] {
            let request = Request::get(uri).body(Body::empty()).unwrap();
            let response = routes().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{uri}");
            let body = response.into_body().collect().await.unwrap().to_bytes();
            assert!(
                String::from_utf8_lossy(&body).contains(needle),
                "{uri}: {needle}"
            );
        }
    }

    /// Add new's one Soulseek search per pause serves albums too: MusicBrainz's albums for the
    /// words go with it to Melete, an album row says who shares it on Soulseek, and the Albums
    /// list is ranked by the server's closeness once Soulseek's users share any.
    #[tokio::test]
    async fn add_new_marks_musicbrainzs_albums_that_soulseeks_users_share() {
        for (uri, needle) in [
            (
                "/web/manage-find.js",
                r#"api("/requests/soulseek/candidates", { method: "POST", body: { q: words, albums } })"#,
            ),
            (
                "/web/manage-find.js",
                "asked.albums = new Map(heard.albums.map((a) => [a.mb_release_group_id, a.detail]));",
            ),
            (
                "/web/manage-find.js",
                r#"g.kind === "album" && shares && g.found ? { ...g, found: ranked(g.found, []) }"#,
            ),
            (
                "/web/manage-find.js",
                r#"row.querySelector(".find-shared")"#,
            ),
            (
                "/web/manage-add-form.js",
                r#"c.kind === "album" ? h("p", { class: "note find-shared", hidden: true }) : null"#,
            ),
        ] {
            let request = Request::get(uri).body(Body::empty()).unwrap();
            let response = routes().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{uri}");
            let body = response.into_body().collect().await.unwrap().to_bytes();
            assert!(
                String::from_utf8_lossy(&body).contains(needle),
                "{uri}: {needle}"
            );
        }
    }

    #[test]
    fn the_header_switches_sides_and_shows_manage_only_once_it_is_open() {
        for side in ["watch", "listen"] {
            assert!(INDEX.contains(&format!(r#"data-side="{side}">"#)), "{side}");
        }
        // Hidden until the admin health answer says this way in opens admin pages.
        assert!(INDEX.contains(r#"data-side="manage" hidden>"#));
        assert!(INDEX.contains(r##"<a href="#/requests">"##));
    }

    #[test]
    fn the_page_sits_in_a_frame_with_a_sidebar_and_a_menu_for_narrow_screens() {
        let frame = INDEX.find(r#"<div class="frame" id="frame">"#).unwrap();
        let sidebar = INDEX.find(r#"<nav class="sidebar" id="sidebar""#).unwrap();
        let toggle = INDEX.find(r#"id="fold-toggle""#).unwrap();
        let main = INDEX.find(r#"<main id="main""#).unwrap();
        assert!(frame < sidebar && sidebar < toggle && toggle < main);
        assert!(INDEX.contains(r#"aria-expanded="false" aria-controls="fold-menu""#));
    }

    #[tokio::test]
    async fn serves_the_music_bar_the_queue_and_the_lyrics() {
        for (uri, needle) in [
            ("/web/music-queue.js", "export function clearAfter"),
            ("/web/music-controls.js", "Repeat: all"),
            ("/web/music-bar.js", "Stop and close the player"),
            ("/web/music-panel.js", r#"role: "tablist""#),
            ("/web/music-lyrics.js", "/lyrics"),
            ("/web/player.css", ".music-panel:modal"),
        ] {
            let request = Request::get(uri).body(Body::empty()).unwrap();
            let response = routes().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{uri}");
            let body = response.into_body().collect().await.unwrap().to_bytes();
            assert!(String::from_utf8_lossy(&body).contains(needle), "{uri}");
        }
    }

    #[test]
    fn lyrics_are_translated_only_when_asked() {
        // A translation sends the song's lines to the translator, so the page asks for one only
        // after a press, never on its own.
        let lyrics = MODULES
            .iter()
            .find(|(name, _)| *name == "music-lyrics.js")
            .unwrap()
            .1;
        assert!(lyrics.contains("const options = { translate: false, pronounce: false };"));
    }

    #[test]
    fn lyrics_timing_moves_both_the_lit_line_and_where_a_line_seeks() {
        let lyrics = module("music-lyrics.js");
        assert!(lyrics.contains("lineAt(lines, audio.currentTime - timing.seconds())"));
        assert!(lyrics.contains("seek(Math.max(0, start + timing.seconds()))"));
        assert!(lyrics.contains("lyricLine(line, i, answer.synced, seekLine)"));
        // Only synced lyrics have times to move.
        assert!(lyrics.contains("timing.box.hidden = !answer.synced;"));
        // Kept by the browser, and working without storage.
        let timing = module("music-lyrics-timing.js");
        assert!(timing.contains(r#"const KEY = "melete.lyrics-offset";"#));
        assert!(timing.contains("try {\n    const value = Number(localStorage.getItem(KEY));"));
        assert!(
            timing.contains("try {\n    if (seconds) localStorage.setItem(KEY, String(seconds));")
        );
        for label in [
            "Show lyrics earlier",
            "Show lyrics later",
            "Reset timing",
            r#""aria-labelledby": "lyrics-timing-name""#,
        ] {
            assert!(timing.contains(label), "{label}");
        }
    }

    #[test]
    fn furigana_is_drawn_over_kanji_when_chosen() {
        let lyrics = module("music-lyrics.js");
        // Asked for with the pronunciation, which brings the readings, and shown only when chosen.
        assert!(
            lyrics
                .contains(r#"if (options.pronounce || furigana) query.set("pronounce", "true");"#)
        );
        assert!(lyrics.contains("ruby: furigana && !readings.hidden ? line.ruby : null,"));
        assert!(lyrics.contains("pronunciation: options.pronounce ? line.pronunciation : null,"));
        // Offered only for Japanese with kanji, and gone where pronunciation is turned off.
        assert!(
            lyrics.contains(
                "readings.hidden = missing.pronounce || !japaneseWithKanji(answer.lines);"
            )
        );
        // Ruby for the eye; a screen reader reads the line as written.
        assert!(
            lyrics.contains(
                r#"h("ruby", {}, p.text, h("rt", { "aria-hidden": "true" }, p.reading))"#
            )
        );
    }

    #[test]
    fn listening_together_does_only_what_the_server_allows() {
        let engine = module("music-together.js");
        for call in [
            r#"api("/music/sessions", { method: "POST", body: here() })"#,
            r#"api("/music/sessions/join", { method: "POST", body: { code } })"#,
            "api(`/music/sessions/${session.id}/leave`, { method: \"POST\" })",
            "api(`/music/sessions/${session.id}`, { method: \"DELETE\" })",
            // Each change names the version it was made against; a refused one follows theirs.
            "body: { version: session.version, ...here() }",
            "if (err.status === 409) return refresh();",
            // Every device follows the event stream's `listening` event.
            r#"source.addEventListener("listening", (message) => {"#,
            // A device picks up the session it's still in after a reload.
            r#"const mine = await api("/music/sessions");"#,
        ] {
            assert!(engine.contains(call), "{call}");
        }
        // Only whoever started it, or an admin, ends it for everyone, as the server allows.
        assert!(engine.contains("session && me && (session.host === me.username || me.is_admin)"));
        let tab = module("music-together-tab.js");
        assert!(tab.contains("mayEnd() ? end : null"));
        assert!(tab.contains(r#""End it""#) && tab.contains(r#""Keep it""#));
        // Sessions need every music library; anyone else is told, not refused.
        assert!(tab.contains("if (!seesAllMusic()) return body.replaceChildren("));
        assert!(engine.contains("if (!seesAllMusic()) return changed();"));
        let panel = module("music-panel.js");
        assert!(panel.contains(r#"const order = ["queue", "lyrics", "together"];"#));
        assert!(module("app.js").contains("startTogether(user);"));
    }

    #[test]
    fn now_playing_goes_full_screen_in_its_covers_colours_and_motion() {
        let panel = module("music-panel.js");
        assert!(panel.contains(r#"iconButton("fullscreen", "Full screen", () => setFull(!full))"#));
        // Escape leaves full screen before it closes anything.
        assert!(panel.contains("panel.addEventListener(\"cancel\", (event) => {\n  if (!full) return;\n  event.preventDefault();"));
        assert!(panel.contains("look.show(track);") && panel.contains("look.pause();"));
        let now = module("music-now.js");
        for colour in [
            r#""--np-bg": colours?.background"#,
            r#""--np-ink": colours?.text1"#,
            r#""--np-soft": colours?.text2"#,
        ] {
            assert!(now.contains(colour), "{colour}");
        }
        // Motion covers: muted, looped, never under reduced motion, on albums and in Now playing.
        let motion = module("music-motion.js");
        assert!(motion.contains("if (!url || stillness.matches) return null;"));
        assert!(motion.contains("video.muted = true;") && motion.contains("loop: true,"));
        assert!(!motion.contains("controls:") && !motion.contains(".controls"));
        assert!(motion.contains("if (!stillness.matches) return;"));
        assert!(module("music-album.js").contains("motionCover(album.motion_cover)"));
        assert!(now.contains("video = motionCover(answer.motion_cover);"));
        let css = MORE_STYLES
            .iter()
            .find(|(n, _)| *n == "player.css")
            .unwrap()
            .1;
        assert!(css.contains(".music-panel.full:modal {"));
        assert!(css.contains("@media (max-width: 48rem) {\n  .music-panel.full:modal {"));
    }

    fn module(name: &str) -> &'static str {
        MODULES.iter().find(|(n, _)| *n == name).unwrap().1
    }

    /// Removing a key says what it takes with it, saving says when the service is off, and a
    /// service turned off by removing its key says Off, not what it needs, whatever switches
    /// are left on.
    #[test]
    fn a_service_turned_off_by_removing_its_key_says_so() {
        let fields = module("service-fields.js");
        assert!(fields.contains("export function clearedWith(service, f)"));
        assert!(fields.contains("(f.clears ?? [])"));
        assert!(fields.contains("too, which can't be kept without it."));
        assert!(fields.contains(r#"remove.setAttribute("aria-describedby", `${removeId}-hint`)"#));
        let services = module("services.js");
        assert!(services.contains(
            "saved.on ? `${s.name} saved, and in use now.` : `${s.name} saved. It's off now.`"
        ));
        assert!(
            services.contains("s.fields.some((f) => !f.input.toggle && !f.input.choice && f.set)")
        );
    }

    /// The AI page: what each feature uses now and what leaves the server for it, then the
    /// local AI, then OpenRouter with its own Turn off; Features and Outside services link
    /// there, and the palette finds it.
    #[test]
    fn the_ai_page_puts_the_local_ai_and_openrouter_together() {
        let page = module("ai-settings.js");
        assert!(page.contains(r#"const [all, { features }] = await Promise.all([api("/settings/services"), api("/admin/local-ai")]);"#));
        assert!(page.contains(r#"group("What each feature uses", featureTable(features))"#));
        assert!(page.contains(r#"h("th", { scope: "col" }, "What leaves the server")"#));
        let local = page
            .find(r#"serviceSection(ctx, local, { heading: "h2" })"#)
            .unwrap();
        let outside = page.find("serviceSection(ctx, openrouter,").unwrap();
        assert!(local < outside, "the local AI comes first");
        assert!(page.contains("actions: onOff(ctx, openrouter)"));
        assert!(page.contains(r#"const turningOn = !s.on && key?.set && toggle.value === "off";"#));
        assert!(page.contains(r#"const value = turningOn ? toggle.input.toggle.on : "off";"#));
        assert!(page.contains("body: { values: { [toggle.name]: value } }"));
        assert!(page.contains("`${turningOn ? \"Turn on\" : \"Turn off\"} ${s.name}`"));
        let services = module("services.js");
        assert!(services.contains(r##"local_ai: { href: "#/admin/system/ai", name: "AI" }"##));
        assert!(services.contains(r##"openrouter: { href: "#/admin/system/ai", name: "AI" }"##));
        assert!(module("manage-services.js").contains(r#"{ key: "ai", name: "AI" }"#));
        assert!(module("admin.js").contains("ai: aiPage,"));
        assert!(module("palette.js").contains(r##"href: "#/admin/system/ai""##));
    }

    #[test]
    fn a_hand_over_keeps_one_listen_per_play() {
        let player = module("music-player.js");
        // The song handed over from ends its listen, heard to the end, before the next one's
        // deck takes over; the next one's starts once, whichever way it began.
        let handed = &player[player.find("function handedOver(").unwrap()..];
        let ended = handed.find("endListen({ completed: true });").unwrap();
        assert!(ended < handed.find("swap();").unwrap());
        assert!(handed.contains("if (sounding) beginListen();"));
        assert!(player.contains("if (!track || listen) return;"));
        assert!(player.contains(r#"audio.addEventListener("playing", beginListen);"#));
        // A song's end taken by a hand-over isn't also ended and loaded the plain way.
        assert!(player.contains("if (finish()) return;\n  endListen({ completed: true });"));
        // The pages, and the player, hear only the deck playing.
        assert!(
            module("music-decks.js")
                .contains("deck === active() && audio.dispatchEvent(new Event(type))")
        );
    }

    #[test]
    fn crossfade_follows_the_apps_rules_and_is_kept_by_the_browser() {
        let mix = module("music-mix.js");
        for rule in [
            "MATCHED_BLEND = 8;",
            "UNMATCHED_BLEND = 4;",
            "SHARE = 0.25;",
            "SHORTEST = 2;",
            "TOLERANCE = 0.06;",
            "STEADY = 0.5;",
            r#"if (keepAlbums && albumRun(from, to)) return { kind: "gapless", overlap: 0 };"#,
            r#"if (!crossfade) return { kind: "cut", overlap: 0 };"#,
        ] {
            assert!(mix.contains(rule), "{rule}");
        }
        let settings = module("music-settings.js");
        assert!(settings.contains("const DEFAULTS = { crossfade: false, keepAlbums: true };"));
        // A browser with its storage turned off still plays, with the defaults.
        for read in [
            "try {\n    const kept = JSON.parse(localStorage.getItem(KEY)",
            "try {\n    localStorage.setItem(KEY, JSON.stringify(choices));",
        ] {
            assert!(settings.contains(read), "{read}");
        }
        assert!(module("account.js").contains("listeningGroup(),"));
    }

    #[test]
    fn the_queue_is_kept_per_user_and_published_only_for_them() {
        let saved = module("music-saved.js");
        // Kept under the signed-in user's id, every one forgotten on signing out.
        assert!(saved.contains("localStorage.setItem(PREFIX + user.id, JSON.stringify(saved));"));
        assert!(saved.contains("JSON.parse(localStorage.getItem(PREFIX + user.id)"));
        assert!(saved.contains(
            "for (const key of Object.keys(localStorage)) if (key.startsWith(PREFIX)) localStorage.removeItem(key);"
        ));
        let app = module("app.js");
        assert!(app.contains("forgetSaved();"));
        assert!(app.contains("startSaved(user);"));
        // Published only for a user who may see all the music, and never while private.
        assert!(saved.contains("if (!user || privately() || !seesAllMusic()) return;"));
        assert!(saved.contains(r#"api("/music/queue", { method: "PUT", body })"#));
        // Picking up offers another device's queue of the last day, never this one's.
        let pickup = module("music-pickup.js");
        assert!(pickup.contains("!q.isCurrentDevice && q.ageSeconds <= DAY"));
        assert!(module("music-home.js").contains("pickUpCard(ctx)"));
        // A restored queue waits, paused, where it was.
        assert!(
            module("music-player.js")
                .contains("return load(queue.position(), { paused: !play, from: kept.elapsed });")
        );
    }

    #[test]
    fn private_listening_sends_no_listen_and_shows_while_on() {
        let player = module("music-player.js");
        // No listen begins while it's on, nor for the song half heard in private once it's off;
        // switching it on ends the one under way, as stopped.
        assert!(player.contains(
            "if (!track || listen) return;\n  // None while listening privately, nor for the song half heard in private.\n  if (privately() || queue.all()[queue.position()] === heldBack) return;"
        ));
        assert!(player.contains("if (wasPrivate) endListen();"));
        // Every listen is sent from these two places only, and both go through `listen`.
        assert_eq!(player.matches(r#"api("/music/plays""#).count(), 2);
        // Kept for the tab, forgotten on signing out, and shown in the bar while on.
        assert!(module("music-extras.js").contains(r#"sessionStorage.setItem(PRIVATE_KEY, "on")"#));
        assert!(module("app.js").contains("forgetExtras();"));
        assert!(module("music-bar.js").contains("privateBadge()"));
        assert!(module("music-panel.js").contains("extrasMenu({ below: true })"));
        // The activity goes on each listen; the sleep timer holds back the next song's hand-over.
        assert!(player.contains("...(tag ? { activity: tag } : {})"));
        assert!(
            module("music-handover.js")
                .contains("if (sleepsAfter(queue.current(), entry.track)) return null;")
        );
    }

    #[test]
    fn infinity_tops_the_queue_up_only_when_on_and_short() {
        let infinity = module("music-infinity.js");
        // Off unless switched on, kept by this browser.
        assert!(infinity.contains(r#"return localStorage.getItem(KEY) === "on";"#));
        assert!(infinity.contains("} catch {\n    return false;\n  }"));
        // Asked when fewer than three are left, one question at a time, once per song and
        // queue length; never while repeating, in a session, or for someone it's closed to.
        assert!(infinity.contains("export const MINIMUM_AHEAD = 3;"));
        assert!(infinity.contains(
            "if (!on || asking || closed || !seesAllMusic() || together().session) return null;"
        ));
        assert!(infinity.contains(r#"if (queue.repeating() !== "off") return null;"#));
        assert!(infinity.contains(
            "if (askedFor?.key === seed.key && askedFor.length === all.length) return null;"
        ));
        assert!(infinity.contains("if (err.status === 403) closed = true;"));
        // Seeded by what's playing and what this tab played lately; nothing queued twice, and
        // an answer for a queue since replaced is dropped.
        assert!(infinity.contains(
            r#"body: { seed: String(seed.track.id), queue: after, recent: recentlyPlayed(), mode: "infinity", limit: BATCH },"#
        ));
        assert!(infinity.contains("next.candidates.filter((c) => !known.has(String(c.id)))"));
        assert!(
            infinity
                .contains("if (!on || !queue.all().includes(seed) || together().session) return;")
        );
        // Its songs go at the end, marked with why, and kept so across a reload.
        assert!(infinity.contains(
            "queue.extend(looseQueue(tracks), tracks.map((t) => why.get(String(t.id))));"
        ));
        let queue = module("music-queue.js");
        assert!(queue.contains("entries.push(...tracks.map((t, i) => entry(t, false, last + 1 + i, reasons[i] ?? \"\")));"));
        assert!(module("music-saved.js").contains("({ track, added, order, infinity })"));
        assert!(module("music-panel.js").contains(r#"why ? ", added by Infinity" : """#));
        // A queue that had run out plays on into them; the listens stay as they were.
        let player = module("music-player.js");
        assert!(player.contains("if (ranOut && at >= 0 && at !== queue.position()) load(at);"));
        assert_eq!(player.matches(r#"api("/music/plays""#).count(), 2);
        // The switch is in the bar and the panel.
        assert!(module("music-bar.js").contains("infinitySwitch(), lyricsButton,"));
        assert!(module("music-panel.js").contains("transport(), infinitySwitch(),"));
    }

    #[test]
    fn radio_starts_from_a_genre_and_a_playlist() {
        assert!(module("music-browse.js").contains("radioButton(() => genreSeed(name), name),"));
        assert!(
            module("music-radio.js")
                .contains("new URLSearchParams({ genre: name, limit: \"100\" })")
        );
        assert!(
            module("music-playlist.js")
                .contains("here.length ? radioButton(async () => queue[0], p.name) : null,")
        );
    }

    #[test]
    fn the_sound_extras_are_off_until_chosen_and_follow_the_browser() {
        let settings = module("music-settings.js");
        assert!(settings.contains(
            r#"const EXTRAS = { eq: "Off", eqGains: [], compressor: false, visualizer: true, output: "" };"#
        ));
        let sound = module("music-sound.js");
        assert!(
            sound.contains("FREQUENCIES = [32, 64, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];")
        );
        assert_eq!(
            sound.matches("\n  [\"").count(),
            14,
            "the apps' fourteen presets"
        );
        // The output device only where the browser lets a page choose it, and never by asking
        // for the microphone to learn the devices' names.
        assert!(sound.contains("typeof AudioContext.prototype.setSinkId === \"function\""));
        assert!(!sound.contains("getUserMedia"));
        // Pauses fade out and resumes fade in; the visualizer rests under reduced motion and
        // says nothing to screen readers.
        let chain = module("music-chain.js");
        assert!(chain.contains("export const PAUSE_FADE = 0.15;"));
        let decks = module("music-decks.js");
        assert!(decks.contains("fadeTo(0);\n    pausing = setTimeout("));
        let bars = module("music-visualizer.js");
        assert!(bars.contains(r#"matchMedia("(prefers-reduced-motion: reduce)")"#));
        assert!(bars.contains(r#""aria-hidden": "true""#));
        assert!(module("music-panel.js").contains("visualizer()"));
    }

    #[test]
    fn level_volume_and_trim_silence_follow_the_apps() {
        let measures = module("music-measures.js");
        // Turned down to -18 LUFS, never up, a master over full scale down until it isn't, and
        // rounded to a hundredth as every app rounds it.
        for rule in [
            "const REFERENCE_LUFS = -18;",
            "if (gain >= 0) return null;",
            "if (Number.isFinite(peak) && peak + gain > 0) gain = -peak;",
            "Math.round(gain * 100) / 100",
            r#"if (!listening("levelVolume")) return 1;"#,
            r#"if (!listening("trimSilence")) return null;"#,
            r#"ask("/aoide/sound-bounds", "bounds", known.bounds)"#,
        ] {
            assert!(measures.contains(rule), "{rule}");
        }
        let settings = module("music-settings.js");
        assert!(settings.contains("const SOUND = { levelVolume: true, trimSilence: true };"));
        assert!(settings.contains("return { ...DEFAULTS, ...SOUND, ...(kept"));
        // A trimmed song starts where its sound does, and ends where it stops: by a hand-over,
        // or as a song's end, its listen ended once like any other.
        let player = module("music-player.js");
        assert!(player.contains("deck.el.currentTime = startOf(track);"));
        assert!(player.contains("startHandOver({ link, handedOver, ended: songEnded });"));
        assert!(player.contains(r#"audio.addEventListener("ended", songEnded);"#));
    }

    #[test]
    fn listen_opens_on_home_with_its_rows_in_order() {
        let home = module("music-home.js");
        let rows = [
            "Jump back in",
            "Discover",
            "Pinned",
            "Recently added",
            "Recently played",
            "Most played lately",
            "Made for you",
            "Moods",
            "Genres",
            "In the house",
        ];
        let at: Vec<usize> = rows
            .iter()
            .map(|r| home.find(&format!(r#", "{r}", "#)).expect(r))
            .collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{rows:?} at {at:?}");
        // `#/music` is Home; the album list has an address of its own, and its old ones lead
        // there.
        let music = module("music.js");
        assert!(
            music.contains(r#"if ((!section || section === "home") && !id) return homePage(ctx);"#)
        );
        assert!(music.contains("location.replace(`#/music/albums?${params}`)"));
        assert!(module("sides.js").contains(r##"name: "Home", href: "#/music","##));
        assert!(module("sides.js").contains(r##"name: "Albums", href: "#/music/albums","##));
    }

    #[test]
    fn a_task_waiting_for_its_first_run_is_scheduled_not_off() {
        // On (active) with no run yet: its next run, before "Not run since the server started".
        let tasks = module("system-upkeep.js");
        let off = tasks.find(r#""Off: its service is off""#).unwrap();
        let scheduled = tasks
            .find("`Scheduled, next run ${due ? \"due now\" : ago(t.next_at)}`")
            .unwrap();
        let not_run = tasks.find(r#""Not run since the server started""#).unwrap();
        assert!(off < scheduled && scheduled < not_run);
        assert!(
            tasks.contains("  if (t.next_at) {\n    const due = t.next_at <= Date.now() / 1000;")
        );
    }

    #[test]
    fn the_library_shuffles_from_home_and_the_songs_page() {
        // The server shuffles (leaving out Not interested songs); the page plays what it answers.
        let play = module("music-play.js");
        assert!(play.contains(
            r#"new URLSearchParams({ ...filters, sort: "random", limit: String(SHUFFLE_SONGS) })"#
        ));
        assert!(play.contains("export const SHUFFLE_SONGS = 500;"));
        let home = module("music-home.js");
        assert!(home.contains(r#""Shuffle my library")"#));
        assert!(home.contains(r#"show("Listen", title, shuffleAll(), root);"#));
        // The Songs page plays or shuffles the songs its list shows, with its search and filters.
        let songs = module("music-browse.js");
        assert!(songs.contains("onclick: start(shuffleLibrary)"));
        assert!(songs.contains("intro: [songActions(), askSection(ctx, params)],"));
        assert!(songs.contains(r#"params.delete("shown");"#));
    }

    #[test]
    fn songs_narrow_to_genres_years_and_likes_and_save_as_collections() {
        let collections = module("music-collections.js");
        assert!(
            collections
                .contains(r#"export const KEYS = ["genres", "year_from", "year_to", "liked"];"#)
        );
        assert!(collections.contains(r#"api("/music/collections", { method: "POST", body: { name: name.value.trim(), ...v } })"#));
        assert!(collections.contains("api(`/music/collections/${c.id}`, { method: \"DELETE\" })"));
        assert!(
            collections.contains(r#"h("label", { for: "collection-liked" }, "Only songs I like")"#)
        );
        // The Songs page carries the panel; the list sends its keys and keeps them in the address.
        assert!(module("music-browse.js").contains(
            "panel: { keys: KEYS, make: (p, change) => collectionFilter(genres, p, change) },"
        ));
        let list = module("music-list.js");
        assert!(
            list.contains("for (const key of keys) if (chosen[key]) query.set(key, chosen[key]);")
        );
        assert!(list.contains(
            "for (const key of v.keys) if (v.chosen[key]) next.set(key, v.chosen[key]);"
        ));
        // The sidebar lists them, each opening the Songs page so narrowed.
        let sidebar = module("music-sidebar.js");
        assert!(sidebar.contains(r#"api("/music/collections").catch(() => ({ items: [] })),"#));
        assert!(
            sidebar.contains(r#"saved.length ? { name: "Collections", items: saved } : null,"#)
        );
        assert!(collections.contains("return `#/music/songs?${params}`;"));
    }

    #[test]
    fn an_artists_albums_are_grouped_by_release_type() {
        let album = module("music-album.js");
        // In this order, each kind under its own heading when there's more than one kind.
        let kinds = [
            r#"["albums", "Albums"]"#,
            r#"["singles", "Singles & EPs"]"#,
            r#"["live", "Live"]"#,
            r#"["compilations", "Compilations"]"#,
        ];
        let at: Vec<usize> = kinds.iter().map(|k| album.find(k).expect(k)).collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{kinds:?}");
        // Live and Compilation (secondary types) come before Single and EP; an album without a
        // known type is under Albums.
        assert!(album.contains(r#"if (secondary.includes("Live")) return "live";"#));
        assert!(
            album.contains(
                r#"if (["Single", "EP"].includes(album.primary_type)) return "singles";"#
            )
        );
        assert!(album.contains(r#"  return "albums";"#));
        assert!(album.contains("? albumGroups(artist.album_list)"));
    }

    #[test]
    fn home_has_favourites_releases_random_albums_and_a_jump_back_in_of_its_own() {
        let home = module("music-home.js");
        let rows = [
            "Recently played",
            "Favourites",
            "Recently released",
            "Most played lately",
            "Moods",
            "Albums to try",
            "Genres",
        ];
        let at: Vec<usize> = rows
            .iter()
            .map(|r| home.find(&format!(r#", "{r}", "#)).expect(r))
            .collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{rows:?} at {at:?}");
        assert!(home.contains(r#"albums({ liked: "true", sort: "random" }),"#));
        assert!(home.contains(r#"albums({ sort: "year" }),"#));
        assert!(home.contains("shuffled(genres).slice(0, GENRES_SHOWN)"));
        // Jump back in: what was started here (albums, playlists, stations), then the play
        // history's albums, each removable.
        assert!(home.contains("jumpBackIn(more.recent, home.recently_played)"));
        let jump = module("music-jump.js");
        assert!(jump.contains("const removed = new Set(recent.removed_albums);"));
        assert!(jump.contains(r#"{ method: "DELETE" }"#));
        assert!(jump.contains("`Remove ${name} from Jump back in`"));
        // Starting an album, a playlist or a station records it.
        let play = module("music-play.js");
        assert!(play.contains(r#"api(`/music/recent/${kind}/${encodeURIComponent(id)}`, { method: "PUT" }).catch(() => {});"#));
        assert!(play.contains(r#"remember("album", album.id);"#));
        assert!(module("music-radio.js").contains(r#"remember("station", seed.id);"#));
        assert!(module("music-playlist.js").contains(r#"remember("playlist", p.id)"#));
        assert!(module("music-album.js").contains(r#"remember("album", album.id)"#));
    }

    #[test]
    fn listen_lists_songs_and_genres_and_starts_radio() {
        let music = module("music.js");
        for route in [
            r#"section === "songs" && !id) return songList"#,
            r#"section === "genres") return id ? genrePage"#,
            r#"section === "radio" && !id) return radioPage"#,
        ] {
            assert!(music.contains(route), "{route}");
        }
        for entry in ["Songs", "Genres", "Radio"] {
            assert!(
                module("sides.js").contains(&format!(r##"name: "{entry}", href: "#/music/"##)),
                "{entry}"
            );
        }
        // Radio asks Aoide's route what follows the seed, then the music API for those tracks.
        let radio = module("music-radio.js");
        assert!(radio.contains(r#"api("/aoide/next", { method: "POST""#));
        assert!(radio.contains("/music/tracks?${new URLSearchParams({ id: ids.join(\",\")"));
        assert!(radio.contains("err.status === 403) return RADIO_CLOSED"));
        assert!(
            module("lib.js").contains(r#"path.startsWith("/aoide/") ? path : `/api/v1${path}`"#)
        );
        for page in ["music-album.js", "music-radio.js"] {
            assert!(module(page).contains("radioButton("), "{page}");
        }
    }

    #[test]
    fn a_track_opens_its_actions_under_its_row() {
        let actions = module("music-actions.js");
        for button in [
            r#""Play next")"#,
            r#""Play last")"#,
            r#""Add to playlist")"#,
            r#""Like")"#,
            "radioButton(",
            "`Go to ${a.name}`",
            r#""Go to the album")"#,
        ] {
            assert!(actions.contains(button), "{button}");
        }
        // A like is written through the music API, and a refusal said in a sentence.
        assert!(actions.contains(r#"/like`, { method: want ? "PUT" : "DELETE" }"#));
        assert!(actions.contains("err.status === 403 ? LIKES_CLOSED"));
        // Escape closes the strip and focus goes back to the row's button.
        assert!(actions.contains(r#"if (event.key !== "Escape") return;"#));
        // Only the caller's own hand-made playlists are offered; a new one can be made.
        let pick = module("music-playlist-pick.js");
        assert!(pick.contains("all.filter((p) => p.mine && !p.smart)"));
        assert!(pick.contains(r#"api("/playlists", { method: "POST", body: { name } })"#));
        assert!(pick.contains("/items`, { method: \"POST\", body: { track_ids: trackIds } }"));
        // The album page: its colours on its head, each track with its actions.
        let album = module("music-album.js");
        assert!(album.contains(r#"head.style.setProperty("--album-bg", colours.background)"#));
        assert!(album.contains("trackActions(t, queue[at], { onAlbum: true })"));
        for button in [r#""Play")"#, r#""Shuffle")"#, r#""Add to playlist")"#] {
            assert!(album.contains(button), "{button}");
        }
    }

    #[test]
    fn get_info_says_what_a_songs_file_is() {
        // In the strip, for everyone (it reads only the track), opening under the buttons.
        let actions = module("music-actions.js");
        assert!(actions.contains(r#""aria-expanded": "false" }, "Get info")"#));
        assert!(actions.contains(r#"infoArea.replaceChildren(opening ? songInfo(track) : "")"#));
        let info = module("music-info.js");
        for field in [
            "track.codec",
            "track.bitrate_kbps",
            "track.sample_rate",
            "track.bit_depth",
            "track.channels",
            "track.isrc",
        ] {
            assert!(info.contains(field), "{field}");
        }
        // What the file doesn't say is left out, not shown empty.
        assert!(info.contains("facts.filter(([, value]) => value)"));
        assert!(module("music-album.js").contains("const parts = [codecName(codec)];"));
    }

    #[test]
    fn a_whole_album_plays_next_or_last_and_its_cards_have_its_actions() {
        // The album page puts all its songs in Next up, first or last.
        let album = module("music-album.js");
        assert!(album.contains("queueButtons(album, async () => queue, said)"));
        let menu = module("music-album-menu.js");
        assert!(menu.contains(r#"button("Play next", playNext,"#));
        assert!(menu.contains(r#"button("Play last", playLast,"#));
        // Every album card has More, opening the album's actions as a popover (Escape and a
        // press outside close it; the browser puts focus back on More).
        assert!(module("music-parts.js").contains("    albumMenu(album),\n"));
        assert!(menu.contains(r#"popover: "auto", role: "group""#));
        assert!(menu.contains(r#"more.setAttribute("popovertarget", id);"#));
        for action in [
            r#"start("Play", "#,
            r#"start("Shuffle", "#,
            "queueButtons(album, queue, said, \"small\")",
            "radioButton(() => albumSeed(album.id), album.title)",
            r#""Add to playlist")"#,
        ] {
            assert!(menu.contains(action), "{action}");
        }
        // The album's tracks are asked for once, when an action first needs them.
        assert!(menu.contains("asked ??= api(`/music/albums/${album.id}`)"));
    }

    #[test]
    fn liked_songs_and_playlists_are_listened_to_and_edited() {
        let music = module("music.js");
        assert!(music.contains(r#"section === "liked" && !id) return likedPage(ctx);"#));
        assert!(music.contains(
            r#"section === "playlists") return id ? playlistPage(decodeURIComponent(id), ctx) : playlistsPage(params, ctx);"#
        ));
        assert!(module("sides.js").contains(r##"{ name: "Liked songs", href: "#/music/liked""##));
        // Each page says in a sentence that the sync log is closed to a user limited to some
        // music libraries, rather than failing.
        let liked = module("music-liked.js");
        assert!(liked.contains(r#"api("/music/likes")"#));
        assert!(liked.contains("emptyState(LIKES_CLOSED)"));
        // Albums are liked on their page and listed on a page of their own.
        assert!(
            music.contains(r#"section === "liked-albums" && !id) return likedAlbumsPage(ctx);"#)
        );
        assert!(
            module("sides.js")
                .contains(r##"{ name: "Liked albums", href: "#/music/liked-albums""##)
        );
        assert!(liked.contains(r#"show("Liked albums", title, emptyState(LIKES_CLOSED))"#));
        assert!(module("music-album.js").contains("seesAllMusic() ? albumLike(album) : null"));
        let actions = module("music-actions.js");
        assert!(actions.contains(
            r#"api(`/music/albums/${album.id}/like`, { method: want ? "PUT" : "DELETE" })"#
        ));
        let list = module("music-playlists.js");
        assert!(list.contains("emptyState(PLAYLISTS_CLOSED)"));
        assert!(list.contains("all.filter((p) => p.folder === folder)"));
        // Only the owner's hand-made playlist is edited: rename, delete, move and remove.
        let one = module("music-playlist.js");
        assert!(one.contains("const editable = now.mine && !now.smart;"));
        for edit in [
            r#"api(path(p), { method: "PUT", body: { name: name.value.trim(), notes: notes.value.trim() || null } })"#,
            r#"api(path(p), { method: "DELETE" })"#,
            r#"change("up", { method: "PUT", body: { index: i - 1 } })"#,
            r#"change("down", { method: "PUT", body: { index: i + 1 } })"#,
            r#"change("remove", { method: "DELETE" })"#,
        ] {
            assert!(one.contains(edit), "{edit}");
        }
        // Deleting is said plainly first, with keeping it the choice that has focus.
        assert!(one.contains("setTimeout(() => keep.focus());"));
        assert!(one.contains("Its songs are worked out from its rules on your Aoide devices"));
    }

    /// Folders are kept, playlists filed and shared, and a song asked for put in a playlist to
    /// wait, through the routes the devices' sync log stands behind.
    #[test]
    fn playlists_are_filed_shared_and_given_songs_to_wait_for() {
        let folders = module("music-playlist-folders.js");
        for call in [
            r#"api("/playlists/folders", { method: "POST", body: { name, parent_id: parentId } })"#,
            r#"api(`/playlists/folders/${encodeURIComponent(folder.id)}`, { method: "PUT", body: { name } })"#,
            r#"api(`/playlists/folders/${encodeURIComponent(folder.id)}`, { method: "DELETE" })"#,
            r#"{ method: "PUT", body: { folder_id: select.value || null } }"#,
        ] {
            assert!(folders.contains(call), "{call}");
        }
        // Deleting a folder is asked first, saying no playlist goes.
        assert!(folders.contains("No playlist is deleted: what's in it moves to"));
        let share = module("music-playlist-share.js");
        for call in [
            r#"api("/aoide/shares"), api("/users/directory")"#,
            r#"body: { playlistId: p.id, granteeUserId: grantee, canEdit }"#,
            r#"{ method: "DELETE" }], `Stopped sharing with ${s.granteeName}.`"#,
        ] {
            assert!(share.contains(call), "{call}");
        }
        // Only the owner's own shares are listed, and only the owner gets Share and Folder.
        assert!(share.contains("s.playlistId === p.id && s.isOwner"));
        let one = module("music-playlist.js");
        assert!(
            one.contains(
                r#"p.mine ? [toggle("folder", "Folder"), toggle("share", "Share")] : null"#
            )
        );
        let pick = module("music-playlist-pick.js");
        assert!(pick.contains(r#"/waiting`, { method: "POST", body: { request_id: waiting } }"#));
        let row = module("requests-row.js");
        assert!(row.contains(
            r#"r.kind === "song" && r.state !== "declined" && !deciding && seesAllMusic()"#
        ));
        assert!(row.contains("playlistPicker([], r.title, { waiting: r.id })"));
    }

    /// A smart playlist's songs are worked out by the server for the listener, on their own
    /// calendar, and play like any list; why they can't be is said.
    #[test]
    fn smart_playlists_play_the_songs_worked_out_for_the_listener() {
        let one = module("music-playlist.js");
        for part in [
            "/songs?offset_minutes=${-new Date().getTimezoneOffset()}",
            "const worked = p.smart ? await smartSongs(p) : null;",
            "page.songs.map((t, i) => songRow(t, () => play(queue, i), trackActions(t, queue[i])))",
            "${page.songsTrouble[0].toUpperCase()}${page.songsTrouble.slice(1)}.",
            "const list = now.smart ? smartList(page)",
        ] {
            assert!(one.contains(part), "{part}");
        }
    }

    /// Smart playlists are made and their rules changed on the web, in the apps' format, with
    /// what the rules give shown as they're edited; the owner and its editors get Edit rules.
    #[test]
    fn smart_rules_are_edited_with_a_live_preview() {
        let editor = module("music-smart-editor.js");
        for part in [
            r#"api("/smart-playlists/songs", { method: "POST", body: { rules: current(), offset_minutes: -new Date().getTimezoneOffset() }, signal: mine.signal })"#,
            "const out = { match: match.value, rules: [...list.children].map((row) => row.read()) };",
            r#"const sortable = FIELDS.filter(([f]) => f !== "genre");"#,
        ] {
            assert!(editor.contains(part), "{part}");
        }
        let one = module("music-playlist.js");
        assert!(one.contains(
            r#"(p.mine || p.can_edit) && p.smart ? toggle("rules", "Edit rules") : null"#
        ));
        assert!(one.contains("api(`${path(p)}/rules`, { method: \"PUT\", body: { rules } })"));
        let list = module("music-playlists.js");
        assert!(list.contains(r#"api("/playlists", { method: "POST", body: { name, rules } })"#));
    }

    /// Mixes: the apps' two built-in smart playlists, with the rules every client makes them
    /// with (and the parity fixture checks), and a mix from a mood only while AI is on.
    #[test]
    fn mixes_are_the_built_ins_and_a_mood_only_while_ai_is_on() {
        let mixes = module("music-mixes.js");
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/aoide/smart-playlists.json"
        ))
        .unwrap();
        for (name, case) in [
            ("Rediscover Mix", "built-in Rediscover Mix, now"),
            ("Heavy Rotation", "built-in Heavy Rotation"),
        ] {
            assert!(mixes.contains(&format!(r#"name: "{name}","#)), "{name}");
            let rules = &fixture["cases"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["name"] == case)
                .unwrap()["rules"];
            for rule in rules["rules"].as_array().unwrap() {
                let written = format!(
                    r#"{{ field: {}, op: {}, value: {} }}"#,
                    rule["field"], rule["op"], rule["value"]
                );
                assert!(mixes.contains(&written), "{name}: {written}");
            }
            assert!(
                mixes.contains(&format!("limit: {},", rules["limit"])),
                "{name}"
            );
        }
        assert!(mixes.contains(r#"sort: { field: "play_count", dir: "desc" },"#));
        assert!(mixes.contains("ai.enabled ? fromMood() : null"));
        assert!(
            mixes.contains(
                r#"api("/ai/music/mix", { method: "POST", body: { description: mood } })"#
            )
        );
        assert!(mixes.contains(r#"api("/playlists", { method: "POST", body: { name: mood.slice(0, 200), rules: found.rules } })"#));
        assert!(
            module("music.js")
                .contains(r#"if (section === "mixes" && !id) return mixesPage(ctx);"#)
        );
    }

    /// Someone a playlist is shared with to edit changes it here as its owner does, but for
    /// Delete, Folder and Share, and adds to it from Add to playlist.
    #[test]
    fn an_editor_changes_a_shared_playlist_but_doesnt_delete_it() {
        let one = module("music-playlist.js");
        for part in [
            "const changing = editable || (now.can_edit && !now.smart);",
            "itemList(now, page, changing)",
            "head(now, page, changing, open)",
            r#"p.mine ? toggle("delete", "Delete") : null"#,
        ] {
            assert!(one.contains(part), "{part}");
        }
        let pick = module("music-playlist-pick.js");
        assert!(pick.contains("all.filter((p) => !p.mine && p.can_edit && !p.smart)"));
    }

    #[test]
    fn album_cards_have_a_heart_that_follows_the_albums_like() {
        assert!(module("music-parts.js").contains("    cardLike(album),\n"));
        let hearts = module("music-album-likes.js");
        for part in [
            "if (!seesAllMusic()) return null;",
            r#""aria-label": `Like ${album.title}`"#,
            r#"button.setAttribute("aria-pressed", String(liked));"#,
            r#"api(`/music/albums/${album.id}/like`, { method: want ? "PUT" : "DELETE" })"#,
            "err.status === 403 ? LIKES_CLOSED",
            // Shown once the likes are known, never saying "not liked" of a liked album.
            "button.hidden = false;",
        ] {
            assert!(hearts.contains(part), "{part}");
        }
        // The album page's Like moves its cards' hearts too, and signing out forgets the likes.
        assert!(module("music-actions.js").contains("albumLikeChanged(album.id, want);"));
        assert!(module("shell.js").contains("forgetAlbumLikes();"));
    }

    #[test]
    fn listens_sidebar_lists_pins_and_playlists_and_forgets_them_on_sign_out() {
        let sides = module("sides.js");
        assert!(sides.contains(
            "more: listenLists().then((lists) => listenGroups(lists, hash, items(yoursEntries()))),"
        ));
        let lists = module("music-sidebar.js");
        for group in [
            r#"closed ? null : { name: "Yours", items: yours }"#,
            r#"{ name: "Pinned", items: pinned }"#,
            r#"{ name: "Playlists", items: lists }"#,
            "`Shared by ${p.owner}: ${p.name}`",
        ] {
            assert!(lists.contains(group), "{group}");
        }
        // Changes made on a page reach the sidebar at once, and the next person in the tab
        // doesn't see the last one's.
        for event in ["melete:pins", "melete:playlists"] {
            assert!(
                lists.contains(&format!(r#"document.addEventListener("{event}", forget);"#)),
                "{event}"
            );
        }
        assert!(module("music-parts.js").contains(r#"new CustomEvent("melete:pins")"#));
        let shell = module("shell.js");
        assert!(shell.contains("forgetListenLists();\n  placeSidebar(null);"));
        assert!(shell.contains(r#"for (const name of ["melete:pins", "melete:playlists"])"#));
    }

    #[test]
    fn busy_buttons_keep_the_keyboards_focus() {
        // A disabled button drops focus; one busy with what it started is held instead.
        assert!(
            module("page-parts.js").contains(r#"button.setAttribute("aria-disabled", "true");"#)
        );
        for name in [
            "music-actions.js",
            "music-radio.js",
            "music-playlist-pick.js",
            "music-playlist.js",
            "music-album.js",
            "music-browse.js",
            "music-home.js",
        ] {
            let body = module(name);
            assert!(body.contains("if (!hold("), "{name}");
            assert!(!body.contains("button.disabled = true;"), "{name}");
        }
    }

    #[test]
    fn hidden_songs_are_closed_to_a_user_limited_to_some_music() {
        assert!(module("music-hidden.js").contains(
            r#"if (!seesAllMusic()) return show("Hidden songs", title, emptyState(SYNC_CLOSED));"#
        ));
        // The strip offers the flags only where likes are open too.
        assert!(module("music-actions.js").contains("open ? flagButtons(track, said) : null,"));
    }

    #[test]
    fn listen_leaves_out_what_a_user_limited_to_some_music_would_be_refused() {
        // The app reads /me's answer once; the pages ask it before asking the server.
        assert!(module("app.js").contains("setMusicAccess(user);"));
        assert!(module("music-access.js").contains("all = user?.sees_all_music !== false;"));
        for (name, guard) in [
            ("music-radio.js", "if (!seesAllMusic()) return [];"),
            (
                "music-radio.js",
                r#"if (!seesAllMusic()) return show("Radio", title, emptyState(RADIO_CLOSED));"#,
            ),
            (
                "music-liked.js",
                r#"if (!seesAllMusic()) return show("Liked songs", title, emptyState(LIKES_CLOSED));"#,
            ),
            ("music-playlists.js", "if (!seesAllMusic()) return show("),
            ("music-playlist.js", "if (!seesAllMusic()) {"),
            (
                "music-home.js",
                r#"seesAllMusic() ? quiet(api("/music/household"), null) : null,"#,
            ),
            ("music-sidebar.js", r#"closed ? [] : api("/playlists")"#),
            (
                "music-actions.js",
                "open ? [pick, likeButton(track, mark, said), radio] : null,",
            ),
            ("music-album.js", "seesAllMusic() ? pick : null,"),
        ] {
            assert!(module(name).contains(guard), "{name}: {guard}");
        }
    }

    #[test]
    fn every_state_colour_is_set_for_both_themes() {
        for state in ["have", "coming", "waiting", "missing", "off", "notyet"] {
            let token = format!("--state-{state}:");
            assert_eq!(STYLES.matches(&token).count(), 2, "{token}");
        }
    }

    #[tokio::test]
    async fn serves_the_stylesheets_linked_in_order() {
        let mut last = INDEX.find(r#"href="/web/app.css""#).unwrap();
        for (name, _) in MORE_STYLES {
            let uri = format!("/web/{name}");
            let request = Request::get(&uri).body(Body::empty()).unwrap();
            let response = routes().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{uri}");
            assert!(
                response.headers()[header::CONTENT_TYPE]
                    .to_str()
                    .unwrap()
                    .starts_with("text/css")
            );
            // Linked after the one before it, so its rules come later in the cascade.
            let at = INDEX.find(&format!(r#"<link rel="stylesheet" href="{uri}">"#));
            assert!(at.is_some_and(|at| at > last), "{uri}");
            last = at.unwrap();
        }
    }

    #[tokio::test]
    async fn serves_the_profile_editor() {
        let request = Request::get("/web/profile-editor.js")
            .body(Body::empty())
            .unwrap();
        let response = routes().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(
            response.headers()[header::CONTENT_TYPE]
                .to_str()
                .unwrap()
                .starts_with("text/javascript")
        );
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert!(String::from_utf8_lossy(&body).contains("/custom-formats"));
    }

    #[test]
    fn the_pages_know_the_check_by_the_servers_own_words() {
        // The pages tell a download being checked against its title from its message.
        let progress = MODULES
            .iter()
            .find(|(name, _)| *name == "progress.js")
            .map(|(_, body)| *body)
            .unwrap();
        let opening: String = crate::transfer::CHECKING.chars().take(29).collect();
        assert_eq!(opening, "checking it's the right title");
        assert!(progress.contains(&format!("startsWith(\"{opening}\")")));
    }

    #[test]
    fn a_collection_emptied_from_its_page_goes_back_to_the_collections() {
        let people = module("people.js");
        // Its page answers 404 once nothing in it is in the library, so the list is shown.
        assert!(people.contains("reload().catch((err) => {"));
        assert!(people.contains(r##"if (err.status === 404) location.hash = "#/collections";"##));
    }

    #[test]
    fn a_collection_made_but_not_added_to_is_offered_rather_than_made_again() {
        let manage = module("manage-collections.js");
        assert!(manage.contains(r##"if (made) draw("#collection-pick");"##));
    }

    /// Every module a served module imports is served too: one left out stops every page that
    /// imports it, the app's first module on.
    #[test]
    fn every_module_imported_is_served() {
        for (name, body) in MODULES {
            for quote in ["from \"/web/", "import(\"/web/"] {
                for part in body.split(quote).skip(1) {
                    let wanted = part.split('"').next().unwrap_or_default();
                    assert!(
                        MODULES.iter().any(|(n, _)| *n == wanted),
                        "{name} imports {wanted}, which isn't served"
                    );
                }
            }
        }
    }

    #[test]
    fn a_book_without_a_cover_shows_its_title() {
        let books = module("books.js");
        assert!(books.contains(r#"import { drawnArt } from "/web/drawn-art.js";"#));
        assert!(books.contains(
            r#"img?.addEventListener("error", () => img.replaceWith(drawnArt(entry.title, { named: true })), { once: true });"#
        ));
        assert!(!books.contains("event.target.remove()"));
    }

    #[test]
    fn the_books_link_asks_only_whether_theres_a_book() {
        let shell = module("shell.js");
        assert!(shell.contains(r#"await api("/books/library?limit=1");"#));
        assert!(!shell.contains(r#"api("/books/library")"#));
    }
}
