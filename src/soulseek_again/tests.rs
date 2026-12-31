use std::sync::Arc;

use super::*;
use crate::db;

/// Now: the searches a run makes are stamped with the clock.
static NOW: std::sync::LazyLock<i64> = std::sync::LazyLock::new(unix_now);

/// Paranoid Android wanted (song 2), searched for on Soulseek `ago` seconds before *NOW.
async fn song(ago: i64) -> SqlitePool {
    let pool = db::open_in_memory().await;
    let preset = crate::music_profiles::lossless(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO libraries (id, name, kind, path) VALUES (3, 'music', 'music', '/music');
         INSERT INTO wanted_songs (id, title, artist, library_id, music_profile_id, source, added_at)
             VALUES (2, 'Paranoid Android', 'Radiohead', 3, ?1, 'manual', 0);
         INSERT INTO searches (id, wanted_song_id, searched_at, indexers) VALUES (1, 2, ?2, '[]');",
    )
    .bind(preset)
    .bind(*NOW - ago)
    .execute(&pool)
    .await
    .unwrap();
    pool
}

/// A Soulseek download of song 2 from `user`, failed `ago` seconds before *NOW.
async fn failed_from(pool: &SqlitePool, id: i64, user: &str, ago: i64) {
    let soulseek = serde_json::json!({"username": user, "folder": "f", "parts": []});
    sqlx::query(
        "INSERT INTO downloads (id, source, soulseek, title, wanted_song_id, decision, state,
             added_at, updated_at) VALUES (?, 'soulseek', ?, 'x', 2, '{}', 'failed', 0, ?)",
    )
    .bind(id)
    .bind(soulseek.to_string())
    .bind(*NOW - ago)
    .execute(pool)
    .await
    .unwrap();
}

fn flac(user: &str) -> serde_json::Value {
    serde_json::json!({"username": user, "hasFreeUploadSlot": true, "files": [{
        "filename": format!("@@{user}\\Radiohead\\OK Computer\\02 Paranoid Android.flac"),
        "size": 10, "bitDepth": 16,
    }]})
}

async fn sources(users: &[&str]) -> (Sources, Arc<std::sync::Mutex<crate::slskd::testing::Seen>>) {
    let answers: Vec<_> = users.iter().map(|u| flac(u)).collect();
    let (slskd, seen) = crate::slskd::testing::start(serde_json::json!(answers), 1).await;
    let sources = Sources {
        slskd: Some(Arc::new(slskd)),
        pipeline: None,
    };
    (sources, seen)
}

/// The users of the song's downloads under way.
async fn grabbed_from(pool: &SqlitePool) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT json_extract(soulseek, '$.username') FROM downloads
         WHERE wanted_song_id = 2 AND state <> 'failed' ORDER BY id",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn a_song_soulseek_couldnt_give_is_searched_again_a_day_on_avoiding_who_failed() {
    let pool = song(AFTER + 1).await;
    // alice refused it a day ago; she still lists it, and so does bob now.
    failed_from(&pool, 5, "alice", AFTER + 1).await;
    let (sources, seen) = sources(&["alice", "bob"]).await;
    let searched = run(&pool, &sources, *NOW).await.unwrap();
    assert_eq!(searched, [Again::Song(2)]);
    assert_eq!(seen.lock().unwrap().texts, ["Radiohead Paranoid Android"]);
    assert_eq!(grabbed_from(&pool).await, ["bob"], "not alice again");
    // On its way now: not searched for again.
    assert!(
        run(&pool, &sources, *NOW + 2 * AFTER)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn a_song_is_searched_again_a_day_apart_three_times_at_most() {
    let pool = song(AFTER + 1).await;
    // Soulseek has nothing for it, every time.
    let (sources, seen) = sources(&[]).await;
    // From the clock now, not NOW: the searches the runs make are stamped with it, and NOW may
    // be from long before this test began, when other tests in the run first read it.
    let mut at = unix_now();
    for time in 1..=TIMES {
        assert_eq!(
            run(&pool, &sources, at).await.unwrap(),
            [Again::Song(2)],
            "time {time}"
        );
        // Not again within a day of that search.
        assert!(
            run(&pool, &sources, at + AFTER - 1)
                .await
                .unwrap()
                .is_empty()
        );
        at += AFTER + 60;
    }
    assert!(
        run(&pool, &sources, at).await.unwrap().is_empty(),
        "three times at most"
    );
    assert_eq!(seen.lock().unwrap().texts.len(), TIMES as usize);
}

#[tokio::test]
async fn nothing_is_searched_again_too_soon_or_while_something_is_on_its_way() {
    // Searched an hour ago.
    let pool = song(3600).await;
    let (sources, _) = sources(&["bob"]).await;
    assert!(run(&pool, &sources, *NOW).await.unwrap().is_empty());
    // Searched a day ago, but a download failed an hour ago (its next source may follow).
    let pool = song(AFTER + 1).await;
    failed_from(&pool, 5, "alice", 3600).await;
    assert!(run(&pool, &sources, *NOW).await.unwrap().is_empty());
    // A download of it on its way.
    sqlx::query("UPDATE downloads SET state = 'downloading', updated_at = 0")
        .execute(&pool)
        .await
        .unwrap();
    assert!(run(&pool, &sources, *NOW).await.unwrap().is_empty());
    // Without slskd, nothing.
    let pool = song(AFTER + 1).await;
    let none = Sources {
        slskd: None,
        pipeline: None,
    };
    assert!(run(&pool, &none, *NOW).await.unwrap().is_empty());
}

#[tokio::test]
async fn an_album_whose_soulseek_downloads_failed_is_searched_again_and_one_never_had_isnt() {
    let pool = db::open_in_memory().await;
    sqlx::query(
        "INSERT INTO wanted_artists (id, mb_artist_id, name, monitored, monitor_new, source, added_at)
             VALUES (1, 'mb-a', 'Radiohead', 1, 'all', 'lidarr', 0);
         INSERT INTO wanted_albums (id, wanted_artist_id, mb_release_group_id, title, monitored, source, added_at)
             VALUES (7, 1, 'rg-7', 'OK Computer', 1, 'lidarr', 0),
                    (8, 1, 'rg-8', 'Kid A', 1, 'lidarr', 0);
         INSERT INTO searches (wanted_album_id, searched_at, indexers) VALUES (7, ?1, '[]'), (8, ?1, '[]');
         INSERT INTO downloads (id, source, soulseek, title, wanted_album_id, decision, state,
             added_at, updated_at)
             VALUES (5, 'soulseek', '{\"username\":\"alice\"}', 'x', 7, '{}', 'failed', 0, ?1);",
    )
    .bind(*NOW - AFTER - 1)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(due_albums(&pool, *NOW).await.unwrap(), [Again::Album(7)]);
    // Not while it isn't monitored.
    sqlx::query("UPDATE wanted_albums SET monitored = 0 WHERE id = 7")
        .execute(&pool)
        .await
        .unwrap();
    assert!(due_albums(&pool, *NOW).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_song_with_no_search_on_record_is_searched_for_unless_the_library_has_it() {
    // Its search cleared (or never made): searched for now, and its best result grabbed.
    let pool = song(AFTER + 1).await;
    sqlx::query("DELETE FROM searches")
        .execute(&pool)
        .await
        .unwrap();
    let (sources, seen) = sources(&["bob"]).await;
    assert_eq!(run(&pool, &sources, *NOW).await.unwrap(), [Again::Song(2)]);
    assert_eq!(seen.lock().unwrap().texts, ["Radiohead Paranoid Android"]);
    assert_eq!(grabbed_from(&pool).await, ["bob"]);

    // Wanted only just now: its request's own search is left to it.
    let pool = song(AFTER + 1).await;
    sqlx::query("DELETE FROM searches")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE wanted_songs SET added_at = ?")
        .bind(*NOW - 60)
        .execute(&pool)
        .await
        .unwrap();
    assert!(run(&pool, &sources, *NOW).await.unwrap().is_empty());

    // The library has it already, from before it was wanted: nothing is fetched.
    let pool = song(AFTER + 1).await;
    sqlx::raw_sql(
        "DELETE FROM searches;
         INSERT INTO music_albums (id, library_id, key, title, artist_name, folder, seen_generation)
             VALUES (1, 3, 'k', 'OK Computer', 'Radiohead', 'a', 1);
         INSERT INTO music_tracks (id, library_id, rel_path, size, modified_at,
             first_seen_generation, seen_generation, album_id, tagged, title, artist, genres)
             VALUES (7, 3, 'a/2', 1, 1, 1, 1, 1, 1, 'Paranoid Android', 'Radiohead', '[]');",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert!(run(&pool, &sources, *NOW).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_search_slskd_never_answered_isnt_one_of_its_tries() {
    let pool = song(AFTER + 1).await;
    sqlx::query("DELETE FROM searches")
        .execute(&pool)
        .await
        .unwrap();
    let (sources, seen) = sources(&["bob"]).await;
    // Signed out, as while it waits for the VPN: nothing is asked or counted, however often.
    seen.lock().unwrap().signed_out = true;
    for hour in 0..5 {
        let said = run(&pool, &sources, *NOW + hour * 3600).await.unwrap_err();
        assert!(
            said.to_string().contains("isn't signed in to Soulseek"),
            "{said}"
        );
    }
    assert!(seen.lock().unwrap().texts.is_empty());
    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM soulseek_again")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(kept, 0);
    // A search that failed (its request's own, say) is on record, and isn't an answer either.
    sqlx::query(
        "INSERT INTO searches (wanted_song_id, searched_at, indexers, soulseek)
         VALUES (2, ?, '[]', '{\"results\":0,\"error\":\"slskd: it timed out\"}')",
    )
    .bind(*NOW - 60)
    .execute(&pool)
    .await
    .unwrap();
    // Back: searched for at once.
    seen.lock().unwrap().signed_out = false;
    assert_eq!(run(&pool, &sources, *NOW).await.unwrap(), [Again::Song(2)]);
    assert_eq!(grabbed_from(&pool).await, ["bob"]);
}

#[tokio::test]
async fn a_song_searched_three_times_is_searched_again_a_month_later() {
    let pool = song(AFTER + 1).await;
    sqlx::query("INSERT INTO soulseek_again (wanted_song_id, times, last_at) VALUES (2, 3, ?)")
        .bind(*NOW - LATER + 60)
        .execute(&pool)
        .await
        .unwrap();
    let (sources, _) = sources(&["bob"]).await;
    assert!(run(&pool, &sources, *NOW).await.unwrap().is_empty());
    assert_eq!(
        run(&pool, &sources, *NOW + 60).await.unwrap(),
        [Again::Song(2)]
    );
    // And one whose searches have been cleared since.
    let pool = song(AFTER + 1).await;
    sqlx::query("DELETE FROM searches")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO soulseek_again (wanted_song_id, times, last_at) VALUES (2, 3, ?)")
        .bind(*NOW - LATER)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(run(&pool, &sources, *NOW).await.unwrap(), [Again::Song(2)]);
}

#[tokio::test]
async fn a_long_list_is_gone_through_a_run_at_a_time_and_the_page_says_how_many_wait() {
    let pool = song(AFTER + 1).await;
    for id in 100..100 + 2 * FIRST_PER_RUN as i64 {
        sqlx::query(
            "INSERT INTO wanted_songs (id, title, artist, library_id, music_profile_id, source,
                 added_at) SELECT ?1, 'Song ' || ?1, 'Someone', library_id, music_profile_id,
                 'manual', ?1 FROM wanted_songs WHERE id = 2",
        )
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    }
    let first = never_searched(&pool, *NOW).await.unwrap();
    assert_eq!(first.len(), FIRST_PER_RUN);
    let waiting = soon(&pool).await.unwrap();
    assert_eq!((waiting.first, waiting.again), (120, 1));
    assert!(!waiting.set_up);
    assert_eq!(waiting.next_at, None, "nothing runs without slskd");
    // Those tried without an answer let the ones never tried go first.
    for again in &first {
        let Again::Song(id) = again else { panic!() };
        sqlx::query(
            "INSERT INTO searches (wanted_song_id, searched_at, indexers, soulseek)
             VALUES (?, ?, '[]', '{\"results\":0,\"error\":\"slskd: it timed out\"}')",
        )
        .bind(id)
        .bind(*NOW)
        .execute(&pool)
        .await
        .unwrap();
    }
    let next = never_searched(&pool, *NOW).await.unwrap();
    assert_eq!(next.len(), FIRST_PER_RUN);
    assert!(next.iter().all(|a| !first.contains(a)));
}
