//! The listening age: how old someone would be who was 18 when the music you play most came out.
//! It's a bit of fun, worked out from your plays and the songs' release years alone: the five
//! years in a row with the most plays, each song counting up to a limit so that one on repeat
//! doesn't decide it.

use std::cmp::Reverse;

use serde_json::{Value, json};
use sqlx::SqlitePool;

use super::super::ApiError;
use super::super::music::tracks_by_id;
use super::super::music_replay::IS_PLAY;
use crate::access::Access;

/// How old the listener is taken to have been in the middle of the years they play most.
const THEN: i64 = 18;
/// The years in a row that are looked at together.
const YEARS: i64 = 5;
/// The most plays one song counts for.
const MOST_OF_ONE: i64 = 10;
/// Songs those years need, and plays counted in all, before they say something.
const ENOUGH_SONGS: usize = 5;
const ENOUGH_PLAYS: i64 = 20;
/// Songs named from those years.
const NAMED: usize = 3;

/// A song played in the period, whose release year is known.
#[derive(sqlx::FromRow)]
struct Song {
    id: i64,
    plays: i64,
    last_at: i64,
    /// The year it first came out.
    released: i64,
    /// Whether this person may see it.
    seen: bool,
}

impl Song {
    fn counted(&self) -> i64 {
        self.plays.min(MOST_OF_ONE)
    }
}

/// The songs `me` played from `from` until before `to` (milliseconds), with the year each first
/// came out: its album's on MusicBrainz, which a reissue doesn't change, else as tagged. A
/// compilation's year says nothing about its songs, so those are left out, as is a year that's
/// still to come in `year`.
async fn songs(
    pool: &SqlitePool,
    access: &Access,
    me: i64,
    (from, to): (Option<i64>, Option<i64>),
    year: i64,
) -> sqlx::Result<Vec<Song>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT t.id, count(*) AS plays, max(p.started_at) AS last_at,
             coalesce(nullif(CAST(substr(r.first_release_date, 1, 4) AS INTEGER), 0), t.year,
                 a.year) AS released, {} AS seen
         FROM music_plays p JOIN music_tracks t ON t.id = p.track_id
         LEFT JOIN music_albums a ON a.id = t.album_id
         LEFT JOIN mb_releases r ON r.id = a.match_release_id
         WHERE p.user_id = ?1 AND (?2 IS NULL OR p.started_at >= ?2)
           AND (?3 IS NULL OR p.started_at < ?3) AND {IS_PLAY}
           AND t.compilation = 0 AND coalesce(a.compilation, 0) = 0
           AND NOT EXISTS (SELECT 1 FROM json_each(r.secondary_types) WHERE value = 'Compilation')
         GROUP BY t.id HAVING released BETWEEN 1900 AND ?4",
        access.track_sql("t")
    )))
    .bind(me)
    .bind(from)
    .bind(to)
    .bind(year)
    .fetch_all(pool)
    .await
}

/// The last of the five years with the most plays, none of them after `year`; none with too
/// little to go by. In a tie, those whose middle is nearest to when the songs came out.
fn most_played_until(songs: &[Song], year: i64) -> Option<i64> {
    if songs.iter().map(Song::counted).sum::<i64>() < ENOUGH_PLAYS {
        return None;
    }
    let first = songs.iter().map(|s| s.released).min()?;
    let last = songs.iter().map(|s| s.released).max()?;
    (first..=year.min(last + YEARS - 1))
        .filter_map(|until| {
            let within = || songs.iter().filter(move |s| in_years(s, until));
            if within().count() < ENOUGH_SONGS {
                return None;
            }
            let plays: i64 = within().map(Song::counted).sum();
            let off: i64 = within()
                .map(|s| s.counted() * (s.released - middle(until)))
                .sum();
            Some((plays, Reverse(off.abs()), until))
        })
        .max()
        .map(|(_, _, until)| until)
}

fn in_years(song: &Song, until: i64) -> bool {
    (until - YEARS + 1..=until).contains(&song.released)
}

fn middle(until: i64) -> i64 {
    until - YEARS / 2
}

/// `me`'s listening age in `year`, from what they played in the span (milliseconds), with the
/// songs of those years they played most; none with too little to go by. A song they may no
/// longer see counts, but isn't named.
pub(in super::super) async fn listening_age(
    pool: &SqlitePool,
    access: &Access,
    me: i64,
    span: (Option<i64>, Option<i64>),
    year: i64,
) -> Result<Option<Value>, ApiError> {
    let mut songs = songs(pool, access, me, span, year).await?;
    let Some(until) = most_played_until(&songs, year) else {
        return Ok(None);
    };
    songs.retain(|s| s.seen && in_years(s, until));
    songs.sort_by_key(|s| Reverse((s.plays, s.last_at, s.id)));
    songs.truncate(NAMED);
    let ids: Vec<i64> = songs.iter().map(|s| s.id).collect();
    let tracks = tracks_by_id(pool, access, me, &ids).await?;
    let named: Vec<Value> = songs
        .iter()
        .filter_map(|s| Some(json!({ "plays": s.plays, "track": tracks.get(&s.id)? })))
        .collect();
    Ok(Some(json!({
        "age": year - middle(until) + THEN,
        "from_year": until - YEARS + 1,
        "to_year": until,
        "top_songs": named,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Songs as `(year, plays)`.
    fn played(songs: &[(i64, i64)]) -> Vec<Song> {
        let songs = songs.iter().enumerate();
        songs
            .map(|(i, &(year, plays))| Song {
                id: i as i64,
                plays,
                last_at: 0,
                released: year,
                seen: true,
            })
            .collect()
    }

    #[test]
    fn its_the_five_years_played_most() {
        let mut songs = played(&[(1967, 5), (1968, 5), (1969, 5), (1970, 5), (1971, 5)]);
        assert_eq!(most_played_until(&songs, 2026), Some(1971));
        songs.extend(played(&[(2024, 4); 6]));
        assert_eq!(most_played_until(&songs, 2026), Some(1971), "25 against 24");
        songs.extend(played(&[(2023, 2)]));
        assert_eq!(most_played_until(&songs, 2026), Some(2026), "26 against 25");
    }

    #[test]
    fn songs_of_one_year_are_in_the_middle_unless_that_is_still_to_come() {
        let songs = played(&[(1985, 4); 5]);
        assert_eq!(most_played_until(&songs, 2026), Some(1987));
        assert_eq!(most_played_until(&songs, 1986), Some(1986));
        assert_eq!(most_played_until(&songs, 1985), Some(1985));
    }

    #[test]
    fn one_song_on_repeat_doesnt_decide_it() {
        let mut songs = played(&[(1970, 900), (1971, 1), (1971, 1), (1972, 1), (1972, 1)]);
        songs.extend(played(&[(2001, 3); 5]));
        assert_eq!(most_played_until(&songs, 2026), Some(2003), "14 against 15");
    }

    #[test]
    fn too_few_songs_or_plays_say_nothing() {
        assert_eq!(most_played_until(&[], 2026), None);
        assert_eq!(most_played_until(&played(&[(1990, 50); 4]), 2026), None);
        assert_eq!(most_played_until(&played(&[(1990, 3); 6]), 2026), None);
        assert!(most_played_until(&played(&[(1990, 4); 5]), 2026).is_some());
    }
}
