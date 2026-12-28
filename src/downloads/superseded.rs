//! A failed download superseded by another: what it was for was brought into the library by
//! another download of the same wanted item, finished after the failed one was grabbed, so
//! the failure is behind it. It stays a failed download, a record of the try, but isn't shown
//! or counted as a failure any more. A failed upgrade of something already in the library
//! isn't superseded by the download that first brought it in, which finished before it.

use super::*;

/// SQL: for download row `d`, when it failed, the id of the first download imported for the
/// same wanted item that finished at or after `d` was grabbed, whichever was grabbed first;
/// NULL when there's none or `d` didn't fail. The same item is the same wanted movie, album,
/// song or book (a comic series isn't: another download may bring other volumes), or for a series every episode of `d`'s season `d` was taken for (one download of
/// several seasons isn't superseded). `d` is code, never input.
pub fn superseded_by(d: &str) -> String {
    let after = format!(
        "i.state = 'imported' AND i.id <> {d}.id
         AND coalesce(i.completed_at, i.updated_at) >= {d}.added_at"
    );
    let first =
        |same: &str| format!("(SELECT min(i.id) FROM downloads i WHERE {same} AND {after})");
    let season = format!("{d}.season");
    let brings = brings_season("i", &season);
    let one = episode_in_season("i", &season);
    let some = episodes_for_season("i", &season);
    // Every episode `d` was taken for is one `i` brought: all of them when `i` took the whole
    // season, else its episode or one of its episodes.
    let covers = format!(
        "(({one} IS NULL AND {some} IS NULL)
          OR ({d}.episode IS NOT NULL
              AND ({d}.episode = {one} OR {d}.episode IN (SELECT value FROM json_each({some}))))
          OR ({d}.episode IS NULL AND {d}.episodes IS NOT NULL AND NOT EXISTS (
              SELECT 1 FROM json_each({d}.episodes) w
              WHERE w.value IS NOT {one}
                AND w.value NOT IN (SELECT value FROM json_each({some})))))"
    );
    format!(
        "(CASE WHEN {d}.state <> 'failed' THEN NULL
              WHEN {d}.wanted_movie_id IS NOT NULL THEN {}
              WHEN {d}.wanted_album_id IS NOT NULL THEN {}
              WHEN {d}.wanted_song_id IS NOT NULL THEN {}
              WHEN {d}.wanted_book_id IS NOT NULL THEN {}
              WHEN {d}.wanted_series_id IS NOT NULL AND {d}.season IS NOT NULL
                   AND {d}.seasons IS NULL THEN {}
         END)",
        first(&format!("i.wanted_movie_id = {d}.wanted_movie_id")),
        first(&format!("i.wanted_album_id = {d}.wanted_album_id")),
        first(&format!("i.wanted_song_id = {d}.wanted_song_id")),
        first(&format!("i.wanted_book_id = {d}.wanted_book_id")),
        first(&format!(
            "i.wanted_series_id = {d}.wanted_series_id AND {brings} AND {covers}"
        )),
    )
}

#[cfg(test)]
mod tests;
