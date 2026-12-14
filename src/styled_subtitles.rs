//! Styled (ASS/SSA) subtitles for anime episodes that have none, fetched only when an admin
//! asks, from the feed at the address entered in Settings ([`feed`]); nothing runs on a
//! schedule. The video is never touched and nothing is written into the library: what's fetched
//! is kept in Melete's data folder ([`keeping`]) and offered beside the file's own tracks.

use std::path::PathBuf;

use sqlx::SqlitePool;

#[expect(
    dead_code,
    reason = "the feed is asked by the fetching step, which checks the timing and comes next"
)]
pub mod feed;
pub mod keeping;

pub use keeping::*;

/// What fetching needs besides the feed.
#[derive(Clone)]
pub struct Tools {
    pub pool: SqlitePool,
    /// The data folder's subtitles folder.
    pub subtitles: PathBuf,
}

/// The feed's address, when one is set.
///
/// # Errors
///
/// When the settings can't be read.
pub async fn address(pool: &SqlitePool) -> sqlx::Result<Option<String>> {
    Ok(crate::settings::value(pool, feed::SETTING)
        .await?
        .filter(|a| !a.trim().is_empty()))
}

#[cfg(test)]
pub(crate) mod tests;
