//! The background work that goes through MusicBrainz, all at its one request a second.

use super::*;

/// Starts matching music, following artists, their portraits (with `wikimedia`), playlist
/// imports, and looking up what was asked for while MusicBrainz didn't answer.
pub(super) fn spawn(
    pool: &SqlitePool,
    mb: &Arc<crate::musicbrainz::Client>,
    wikimedia: Option<&Arc<crate::wikimedia::Client>>,
    sources: &fulfil::Sources,
    tasks: &mut Vec<JoinHandle<()>>,
) {
    tasks.push(tokio::spawn(crate::background::match_music(
        pool.clone(),
        mb.clone(),
    )));
    // Followed artists' new albums, through the same client and its pace.
    tasks.push(tokio::spawn(follow::run(pool.clone(), mb.clone())));
    if let Some(wikimedia) = wikimedia {
        tasks.push(tokio::spawn(crate::artist_portraits::run(
            pool.clone(),
            mb.clone(),
            wikimedia.clone(),
        )));
    }
    tasks.push(tokio::spawn(playlist_import::work(
        pool.clone(),
        mb.clone(),
        sources.clone(),
    )));
    tasks.push(tokio::spawn(crate::asked_later::work(
        pool.clone(),
        mb.clone(),
        sources.clone(),
    )));
}
