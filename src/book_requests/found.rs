//! A comic request for a series found on MangaUpdates: its title, whether it's manga, and
//! whether new volumes may come are taken from what MangaUpdates said; asked for in colour, a
//! coloured edition MangaUpdates lists as a series of its own is asked for instead.

use super::*;

/// The kinds MangaUpdates lists that a manga library takes.
const MANGA_KINDS: [&str; 4] = ["Manga", "Manhwa", "Manhua", "Doujinshi"];

/// Fills in `asked` from series `asked.mu_series_id` as kept: its title; manga by its kind
/// unless `new` says; not following new volumes of a complete series unless `new` says.
/// Refused when no search found it lately.
pub(super) async fn from_mangaupdates(
    pool: &SqlitePool,
    new: &NewBookRequest,
    asked: &mut Asked,
) -> anyhow::Result<Result<(), Refused>> {
    let Some(id) = asked.mu_series_id else {
        return Ok(Ok(()));
    };
    let Some(series) = crate::mangaupdates::kept(pool, id).await? else {
        return Ok(Err(Refused::Invalid(
            "mu_series_id names no series a search found lately; search for it again".into(),
        )));
    };
    asked.title = series.title;
    if new.manga.is_none() {
        asked.manga = Some(
            series
                .kind
                .as_deref()
                .is_some_and(|k| MANGA_KINDS.contains(&k)),
        );
    }
    if asked.manga != Some(true) && asked.colour.is_some() {
        return Ok(Err(Refused::Invalid("colour is for a manga".into())));
    }
    if new.follow.is_none() && series.complete == Some(true) {
        asked.follow = Some(false);
    }
    Ok(Ok(()))
}

/// Asked for in colour, a series with a coloured edition of its own is asked for as that
/// edition.
pub(super) async fn coloured_edition(pool: &SqlitePool, asked: &mut Asked) -> sqlx::Result<()> {
    let Some(id) = asked.mu_series_id else {
        return Ok(());
    };
    if asked.colour.as_deref() != Some("colour") {
        return Ok(());
    }
    if let Some(series) = crate::mangaupdates::kept(pool, id).await?
        && let (Some(coloured), Some(title)) = (series.coloured_id, series.coloured_title)
    {
        asked.mu_series_id = Some(coloured);
        asked.title = title;
    }
    Ok(())
}
