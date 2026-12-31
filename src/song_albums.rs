//! What an album wanted for a song is: its type and release date, looked up on MusicBrainz. A
//! song asked for knows its album by id and title alone, and an album with no date reads as one
//! that isn't out, is never missing and is never searched for. What leaves the server: release
//! groups' MusicBrainz ids, to MusicBrainz.

use std::future::Future;

use sqlx::SqlitePool;

use crate::musicbrainz::{self, ReleaseGroupDetail};

/// Albums looked up in one go at most; the rest wait for the next.
const AT_ONCE: i64 = 50;

/// Looks up the albums wanted for songs whose type and date aren't known, with `look` (a release
/// group by its id): only `album` when one is given. Returns how many were filled in. One
/// MusicBrainz doesn't have is left; any other failure ends the round, and the next asks again.
pub async fn look_up<F, Fut>(pool: &SqlitePool, look: F, album: Option<i64>) -> sqlx::Result<usize>
where
    F: Fn(String) -> Fut,
    Fut: Future<Output = Result<ReleaseGroupDetail, musicbrainz::Error>>,
{
    let due: Vec<(i64, String)> = sqlx::query_as(
        "SELECT w.id, w.mb_release_group_id FROM wanted_albums w
         WHERE w.release_date IS NULL AND w.album_type IS NULL AND (?1 IS NULL OR w.id = ?1)
           AND EXISTS (SELECT 1 FROM wanted_songs s WHERE s.wanted_album_id = w.id)
         ORDER BY w.id LIMIT ?2",
    )
    .bind(album)
    .bind(AT_ONCE)
    .fetch_all(pool)
    .await?;
    let mut filled = 0;
    for (id, group) in due {
        let found = match look(group).await {
            Ok(found) => found,
            Err(musicbrainz::Error::NotFound) => continue,
            Err(err) => {
                tracing::warn!(album = id, error = %err, "couldn't look up a song's album");
                break;
            }
        };
        let secondary = serde_json::to_string(found.secondary_types.as_deref().unwrap_or_default())
            .unwrap_or_else(|_| "[]".into());
        sqlx::query(
            "UPDATE wanted_albums SET album_type = ?, secondary_types = ?,
                 release_date = nullif(?, '') WHERE id = ?",
        )
        .bind(&found.primary_type)
        .bind(secondary)
        .bind(&found.first_release_date)
        .bind(id)
        .execute(pool)
        .await?;
        filled += 1;
    }
    Ok(filled)
}

/// [`look_up`] with MusicBrainz itself, a failure to write only logged.
pub async fn fill(pool: &SqlitePool, mb: &musicbrainz::Client, album: Option<i64>) {
    let look = |id: String| async move { mb.release_group(&id).await };
    match look_up(pool, look, album).await {
        Ok(0) => {}
        Ok(filled) => tracing::info!(filled, "looked up when songs' albums came out"),
        Err(err) => tracing::warn!(error = %err, "couldn't keep when songs' albums came out"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    const GROUP: &str = "b1392450-e666-3926-a536-22c65f834433";

    fn detail(date: Option<&str>) -> ReleaseGroupDetail {
        ReleaseGroupDetail {
            id: GROUP.into(),
            title: "OK Computer".into(),
            primary_type: Some("Album".into()),
            secondary_types: Some(vec!["Live".into()]),
            first_release_date: date.map(str::to_owned),
            artist_credit: Vec::new(),
        }
    }

    async fn rig() -> SqlitePool {
        let pool = db::open_in_memory().await;
        sqlx::query(
            "INSERT INTO wanted_artists (id, mb_artist_id, name, monitored, monitor_new, source, added_at)
                 VALUES (1, 'a74b1b7f-71a5-4011-9441-d0b5e4122711', 'Radiohead', 1, 'none', 'manual', 0);
             INSERT INTO wanted_albums (id, wanted_artist_id, mb_release_group_id, title, monitored, source, added_at)
                 VALUES (5, 1, 'b1392450-e666-3926-a536-22c65f834433', 'OK Computer', 1, 'manual', 0),
                        (6, 1, 'announced', 'Announced', 1, 'manual', 0);
             INSERT INTO wanted_songs (id, title, artist, wanted_album_id, source, added_at)
                 VALUES (2, 'Airbag', 'Radiohead', 5, 'manual', 0);",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool
    }

    async fn known(pool: &SqlitePool, id: i64) -> (Option<String>, Option<String>) {
        sqlx::query_as("SELECT album_type, release_date FROM wanted_albums WHERE id = ?")
            .bind(id)
            .fetch_one(pool)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn a_songs_album_learns_when_it_came_out() {
        let pool = rig().await;
        let looked = look_up(&pool, |_| async { Ok(detail(Some("1997-05-21"))) }, None).await;
        assert_eq!(looked.unwrap(), 1, "the song's album, not one announced");
        let (kind, date) = known(&pool, 5).await;
        assert_eq!(
            (kind.as_deref(), date.as_deref()),
            (Some("Album"), Some("1997-05-21"))
        );
        assert_eq!(known(&pool, 6).await, (None, None));
        // Known now, so it isn't asked about again.
        let again = look_up(&pool, |_| async { Ok(detail(None)) }, None).await;
        assert_eq!(again.unwrap(), 0);
    }

    #[tokio::test]
    async fn an_album_musicbrainz_cant_give_stays_as_it_is() {
        let pool = rig().await;
        let looked = look_up(
            &pool,
            |_| async { Err(musicbrainz::Error::NotFound) },
            Some(5),
        )
        .await;
        assert_eq!(looked.unwrap(), 0);
        assert_eq!(known(&pool, 5).await, (None, None));
    }
}
