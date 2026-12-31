//! What may be fetched again or next: a title removed to make room, the next best after a failed
//! release, an episode a pack came too early for, a release missed while Deluge was down.

use super::*;
use crate::transfer::{Again, search_again_for};

const BEST: &str =
    "Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX.DV.HDR.HEVC.TrueHD.Atmos.7.1-FraMeSToR";
const NEXT: &str = "Dune.Part.Two.2024.1080p.WEB-DL.DDP5.1.H.264-FLUX";

fn pipeline(url: &str) -> Pipeline {
    Pipeline {
        deluge: crate::deluge::Client::new(url, Secret::for_tests("pw")).unwrap(),
        fetcher: downloads::Fetcher::new().unwrap(),
        seedbox: None,
    }
}

/// Dune wanted, both releases listed, and the best grabbed.
async fn dune_grabbed() -> (SqlitePool, crate::fulfil::Sources, testing::Shared, Target) {
    let pool = setup().await;
    let dune = Target::Movie(want_dune(&pool).await);
    let feed = indexer(&pool, "[2000]").await;
    feed.lock().unwrap().0 = releases(&[(BEST, ""), (NEXT, "")]);
    let (url, fake) = testing::start().await;
    let sources = crate::fulfil::Sources {
        pipeline: Some(Arc::new(pipeline(&url))),
        ..crate::fulfil::Sources::default()
    };
    let first = search_again_for(&pool, &sources, dune).await.unwrap();
    assert!(matches!(first, Again::Grabbed(ref t) if t == BEST));
    (pool, sources, fake, dune)
}

#[tokio::test]
async fn a_failed_torrent_with_nothing_to_bring_home_leaves_the_way_to_the_next_best() {
    let (pool, sources, _fake, dune) = dune_grabbed().await;
    // Finished on the seedbox, its copy home failed: it's tried again, not fetched twice over.
    sqlx::query("UPDATE downloads SET state = 'failed', completed_at = 5, message = 'x'")
        .execute(&pool)
        .await
        .unwrap();
    let again = search_again_for(&pool, &sources, dune).await.unwrap();
    assert!(matches!(again, Again::Not(_)));
    // Gone from Deluge before it finished: it may be going on where Melete can't see it for now.
    sqlx::query("UPDATE downloads SET completed_at = NULL, missing_since = ?")
        .bind(unix_now() - 3600)
        .execute(&pool)
        .await
        .unwrap();
    let again = search_again_for(&pool, &sources, dune).await.unwrap();
    assert!(matches!(again, Again::Not(_)));
    // A day later: nothing of it to bring home.
    sqlx::query("UPDATE downloads SET missing_since = ?")
        .bind(unix_now() - 25 * 3600)
        .execute(&pool)
        .await
        .unwrap();
    let again = search_again_for(&pool, &sources, dune).await.unwrap();
    assert!(matches!(again, Again::Grabbed(ref t) if t == NEXT));
}

/// Removing a title to make room says "not now", not "never": wanted again, it's fetched again,
/// the same torrent too, which stays Melete's to clear from Deluge while it has Melete's label.
#[tokio::test]
async fn a_title_removed_to_make_room_can_be_fetched_again() {
    for label in ["melete", "someone-elses"] {
        let (pool, sources, fake, dune) = dune_grabbed().await;
        sqlx::query("UPDATE downloads SET state = 'imported', updated_at = 0")
            .execute(&pool)
            .await
            .unwrap();
        let kept = search_again_for(&pool, &sources, dune).await.unwrap();
        assert!(matches!(kept, Again::Not(_)), "deleted by hand, say");
        sqlx::query("UPDATE downloads SET removed_at = 5")
            .execute(&pool)
            .await
            .unwrap();
        for torrent in fake.lock().unwrap().torrents.values_mut() {
            torrent["label"] = label.into();
        }
        let again = search_again_for(&pool, &sources, dune).await.unwrap();
        assert!(matches!(again, Again::Grabbed(ref t) if t == BEST));
        let rows: Vec<(String, String, bool, Option<i64>)> =
            sqlx::query_as("SELECT title, state, added_here, removed_at FROM downloads")
                .fetch_all(&pool)
                .await
                .unwrap();
        let ours = label == "melete";
        assert_eq!(rows, [(BEST.into(), "downloading".into(), ours, None)]);
    }
}

/// A pack grabbed while the season was still airing brought what there was of it.
#[tokio::test]
async fn a_settled_pack_counts_only_for_the_episodes_it_brought() {
    let new = "[SubsPlease] Some Anime - 31 (1080p) [ABCD1234].mkv";
    // Season 2 starts at the 25th: its first is the 25th, and the 31st its seventh.
    let had = "[SubsPlease] Some Anime - 25 (1080p) [ABCD1234].mkv";
    let pool = setup().await;
    let (pipeline, _fake) = some_anime(&pool, &[(2, 1, "S02E01.mkv")], &[had, new]).await;
    sqlx::query(
        "UPDATE media_files SET missing_since = 5;
         UPDATE libraries SET last_scan_at = 10;
         INSERT INTO downloads (infohash, title, wanted_series_id, season, decision, state,
             added_at, updated_at, placed)
         SELECT 'a11bae70b2fdd9eb95b63e746f8594dce2650b0c', 'Some.Anime.S02.1080p.BluRay', 1, 2,
             '{}', 'imported', 0, 0, json_array(l.path || '/' || f.rel_path)
         FROM media_files f JOIN libraries l ON l.id = f.library_id",
    )
    .execute(&pool)
    .await
    .unwrap();
    let client = torznab::Client::new().unwrap();
    let view = sync(&pool, &client, None, Some(&pipeline))
        .await
        .unwrap()
        .unwrap();
    let titles: Vec<&str> = view.grabbed.iter().map(|g| g.title.as_str()).collect();
    assert_eq!(
        titles,
        [new],
        "the one it brought, gone since, isn't fetched again"
    );
}

#[tokio::test]
async fn a_pack_whose_episodes_cant_be_told_counts_for_every_episode() {
    // One file with no known episode, or one renamed since: which it was isn't known.
    for changed in [
        "UPDATE media_files SET season = NULL, episode = NULL WHERE rel_path LIKE '%What%'",
        "UPDATE media_files SET rel_path = 'Some Anime/Renamed.mkv' WHERE rel_path LIKE '%What%'",
    ] {
        nothing_new_beside(changed).await;
    }
}

async fn nothing_new_beside(changed: &'static str) {
    let new = "[SubsPlease] Some Anime - 31 (1080p) [ABCD1234].mkv";
    let pool = setup().await;
    let files = [(2, 1, "S02E01.mkv"), (2, 2, "What is this.mkv")];
    let (pipeline, _fake) = some_anime(&pool, &files, &[new]).await;
    sqlx::query(
        "UPDATE libraries SET last_scan_at = 10;
         INSERT INTO downloads (infohash, title, wanted_series_id, season, decision, state,
             added_at, updated_at, placed)
         SELECT 'a11bae70b2fdd9eb95b63e746f8594dce2650b0c', 'Some.Anime.S02.1080p.BluRay', 1, 2,
             '{}', 'imported', 0, 0, json_group_array(l.path || '/' || f.rel_path)
         FROM media_files f JOIN libraries l ON l.id = f.library_id",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(changed).execute(&pool).await.unwrap();
    let client = torznab::Client::new().unwrap();
    let view = sync(&pool, &client, None, Some(&pipeline))
        .await
        .unwrap()
        .unwrap();
    assert!(view.grabbed.is_empty(), "{changed}: {:?}", view.grabbed);
}

#[tokio::test]
async fn a_release_missed_while_deluge_was_down_is_looked_at_again() {
    let pool = setup().await;
    want_dune(&pool).await;
    let feed = indexer(&pool, "[2000]").await;
    feed.lock().unwrap().0 = releases(&[(NEXT, "")]);
    let client = torznab::Client::new().unwrap();
    let down = pipeline("http://127.0.0.1:1");
    let view = sync(&pool, &client, None, Some(&down))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(view.grabbed.len(), 1);
    assert!(view.grabbed[0].refused.is_some(), "{:?}", view.grabbed);

    let (url, _fake) = testing::start().await;
    let up = pipeline(&url);
    let view = sync(&pool, &client, None, Some(&up))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(view.grabbed.len(), 1, "the feed still lists it");
    assert!(view.grabbed[0].download_id.is_some(), "{:?}", view.grabbed);
    let view = sync(&pool, &client, None, Some(&up))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(view.new_releases, 0, "grabbed, so looked at");
}

/// A link that never works isn't asked for every quarter of an hour for ever.
#[tokio::test]
async fn a_release_that_keeps_failing_is_given_up_on() {
    let pool = setup().await;
    want_dune(&pool).await;
    let feed = indexer(&pool, "[2000]").await;
    feed.lock().unwrap().0 = releases(&[(NEXT, "")]);
    let client = torznab::Client::new().unwrap();
    let down = pipeline("http://127.0.0.1:1");
    let mut tried = 0;
    while tried < 50 {
        let view = sync(&pool, &client, None, Some(&down))
            .await
            .unwrap()
            .unwrap();
        if view.new_releases == 0 {
            break;
        }
        tried += 1;
    }
    assert_eq!(tried, 20);
}

/// Waiting for room asks nothing of anyone, so it uses up none of a release's tries.
#[tokio::test]
async fn waiting_for_room_doesnt_count_as_a_try() {
    let pool = setup().await;
    let grabbed = |why: String| Grabbed {
        release_id: 1,
        title: NEXT.into(),
        upgrade: false,
        download_id: None,
        refused: Some(why),
    };
    let (no_room, down) = (
        grabbed(Refused::NoRoom.to_string()),
        grabbed(Refused::Deluge("can't reach Deluge: timed out".into()).to_string()),
    );
    let now = unix_now();
    for _ in 0..30 {
        sqlx::query(
            "INSERT INTO rss_syncs (synced_at, indexers, new_releases, grabbed) VALUES (?, '[]', 1, ?)",
        )
        .bind(now)
        .bind(serde_json::to_string(&[&no_room]).unwrap())
        .execute(&pool)
        .await
        .unwrap();
    }
    let failed = [down];
    let again = later::again(&pool, 0, &failed, now).await.unwrap();
    assert_eq!(again, [NEXT]);
}

/// A sync and a request run side by side; each found another release of the same film.
#[tokio::test]
async fn two_searches_at_once_fetch_a_film_once() {
    let pool = setup().await;
    let dune = Target::Movie(want_dune(&pool).await);
    let feed = indexer(&pool, "[2000]").await;
    let client = torznab::Client::new().unwrap();
    let mut searches = Vec::new();
    for release in [BEST, NEXT] {
        feed.lock().unwrap().0 = releases(&[(release, "")]);
        let id = search::search(&pool, &client, None, dune).await.unwrap();
        searches.push(id.unwrap());
    }
    let (url, fake) = testing::start().await;
    let pipeline = pipeline(&url);
    let (mut a, mut b) = (Vec::new(), Vec::new());
    let (first, second) = tokio::join!(
        grab_for(&pool, &pipeline, dune, searches[0], &mut a),
        grab_for(&pool, &pipeline, dune, searches[1], &mut b),
    );
    first.unwrap();
    second.unwrap();
    assert_eq!(a.len() + b.len(), 1, "{a:?} {b:?}");
    assert_eq!(fake.lock().unwrap().torrents.len(), 1);
}
