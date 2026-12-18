use super::*;
use crate::access::Access;

/// Alice and Bob, a series with three episodes of season 1 on disk (the third missing) and a
/// film in another library.
async fn setup() -> (SqlitePool, i64, i64) {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'shows', 'shows', '/s'),
             (2, 'films', 'movies', '/f');
         INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (1, 1, 'Show', 'Show', 1);
         INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (1, 2, 'Film', 'Film', 1);
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, series_id,
             movie_id, season, episode, first_seen_generation, seen_generation) VALUES
             (1, 1, 'Show/e1.mkv', 1, 0, 1, NULL, 1, 1, 1, 1),
             (2, 1, 'Show/e2.mkv', 1, 0, 1, NULL, 1, 2, 1, 1),
             (3, 1, 'Show/e3.mkv', 1, 0, 1, NULL, 1, 3, 1, 1),
             (4, 2, 'Film/film.mkv', 1, 0, NULL, 1, NULL, NULL, 1, 1);
         UPDATE media_files SET missing_since = 5 WHERE id = 3;",
    )
    .execute(&pool)
    .await
    .unwrap();
    let alice = crate::auth::testing::user(&pool, "alice", false).await.id;
    let bob = crate::auth::testing::user(&pool, "bob", false).await.id;
    (pool, alice, bob)
}

async fn progress(pool: &SqlitePool, party: i64, file: i64, position: f64, watched: bool, at: i64) {
    sqlx::query(
        "INSERT INTO party_progress (party_id, file_id, position_seconds, watched, updated_at)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(party)
    .bind(file)
    .bind(position)
    .bind(watched)
    .bind(at)
    .execute(pool)
    .await
    .unwrap();
}

fn picks(entries: &[history::Entry]) -> Vec<(i64, &str)> {
    entries
        .iter()
        .map(|e| (e.file_id, e.kind.as_str()))
        .collect()
}

#[tokio::test]
async fn a_party_is_listed_for_who_made_it_and_only_they_rename_or_delete_it() {
    let (pool, alice, bob) = setup().await;
    let id = create(&pool, alice, "  Friday anime ")
        .await
        .unwrap()
        .unwrap();
    let listed = list(&pool, alice).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "Friday anime");
    assert_eq!(listed[0].owner, "alice");
    assert!(list(&pool, bob).await.unwrap().is_empty());
    assert!(one(&pool, bob, id).await.unwrap().is_none());

    // Bob is in it now (as a session will put him), but didn't make it.
    sqlx::query("INSERT INTO party_people (party_id, user_id, added_at) VALUES (?, ?, 0)")
        .bind(id)
        .bind(bob)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(list(&pool, bob).await.unwrap().len(), 1);
    assert_eq!(
        people(&pool, id).await.unwrap(),
        vec![(alice, "alice".to_owned()), (bob, "bob".to_owned())]
    );
    assert_eq!(
        rename(&pool, bob, id, "Mine").await.unwrap(),
        Err(Refused::NotOwner)
    );
    assert_eq!(
        delete(&pool, bob, id).await.unwrap(),
        Err(Refused::NotOwner)
    );
    assert_eq!(
        rename(&pool, alice, 99, "Mine").await.unwrap(),
        Err(Refused::NotFound)
    );
    rename(&pool, alice, id, "Sunday films")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        one(&pool, bob, id).await.unwrap().unwrap().name,
        "Sunday films"
    );

    // Deleting it takes its history, and leaves each member's own.
    progress(&pool, id, 1, 0.0, true, 10).await;
    sqlx::query(
        "INSERT INTO playback_progress (user_id, file_id, position_seconds, watched, updated_at)
         VALUES (?, 1, 0, 1, 10)",
    )
    .bind(alice)
    .execute(&pool)
    .await
    .unwrap();
    delete(&pool, alice, id).await.unwrap().unwrap();
    assert!(list(&pool, alice).await.unwrap().is_empty());
    let left: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM party_progress), (SELECT count(*) FROM playback_progress)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, (0, 1));
}

#[tokio::test]
async fn names_are_trimmed_and_held_to_sixty_characters() {
    let (pool, alice, _) = setup().await;
    for bad in ["", "   ", "tab\there", &"x".repeat(61)] {
        assert!(
            matches!(
                create(&pool, alice, bad).await.unwrap(),
                Err(Refused::Invalid(_))
            ),
            "{bad:?}"
        );
    }
    let id = create(&pool, alice, &"é".repeat(60))
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(
        rename(&pool, alice, id, "").await.unwrap(),
        Err(Refused::Invalid(_))
    ));
}

#[tokio::test]
async fn the_list_puts_the_party_watched_most_recently_first() {
    let (pool, alice, _) = setup().await;
    let older = create(&pool, alice, "Older").await.unwrap().unwrap();
    let newer = create(&pool, alice, "Newer").await.unwrap().unwrap();
    let ids = |parties: Vec<Party>| parties.into_iter().map(|p| p.id).collect::<Vec<_>>();
    assert_eq!(ids(list(&pool, alice).await.unwrap()), vec![newer, older]);
    // Watched together after both were made: a time in Unix seconds well past their making.
    progress(&pool, older, 4, 30.0, false, now_ms() / 1000 + 60).await;
    assert_eq!(ids(list(&pool, alice).await.unwrap()), vec![older, newer]);
}

#[tokio::test]
async fn next_up_picks_up_where_the_party_got_to_not_where_each_member_did() {
    let (pool, alice, _) = setup().await;
    let party = create(&pool, alice, "Us").await.unwrap().unwrap();
    let everything = Access::everything();
    assert!(
        history::up_next(&pool, party, &everything, 10)
            .await
            .unwrap()
            .is_empty()
    );

    // Alice watched ahead alone: the party's next up doesn't move.
    sqlx::query(
        "INSERT INTO playback_progress (user_id, file_id, position_seconds, watched, updated_at)
         VALUES (?, 1, 0, 1, 50), (?, 2, 0, 1, 60)",
    )
    .bind(alice)
    .bind(alice)
    .execute(&pool)
    .await
    .unwrap();
    progress(&pool, party, 1, 0.0, true, 10).await;
    let next = history::up_next(&pool, party, &everything, 10)
        .await
        .unwrap();
    assert_eq!(picks(&next), vec![(2, "next")]);
    assert_eq!(next[0].title, "Show");
    assert_eq!((next[0].season, next[0].episode), (Some(1), Some(2)));

    // Partway through episode 2 together, then a film: the film, then episode 2, each once.
    progress(&pool, party, 2, 300.0, false, 20).await;
    progress(&pool, party, 4, 600.0, false, 30).await;
    let next = history::up_next(&pool, party, &everything, 10)
        .await
        .unwrap();
    assert_eq!(picks(&next), vec![(4, "resume"), (2, "resume")]);
    assert_eq!(next[1].position_seconds, 300.0);

    // Episode 2 watched: episode 3 is missing from disk, so the series has nothing next.
    sqlx::query("UPDATE party_progress SET watched = 1, position_seconds = 0 WHERE file_id = 2")
        .execute(&pool)
        .await
        .unwrap();
    let next = history::up_next(&pool, party, &everything, 10)
        .await
        .unwrap();
    assert_eq!(picks(&next), vec![(4, "resume")]);
    let watched = history::watched(&pool, party, &everything, 10)
        .await
        .unwrap();
    assert_eq!(
        picks(&watched),
        vec![(4, "started"), (2, "watched"), (1, "watched")]
    );
}

#[tokio::test]
async fn history_and_next_up_show_only_what_the_member_may_see() {
    let (pool, alice, _) = setup().await;
    let party = create(&pool, alice, "Us").await.unwrap().unwrap();
    progress(&pool, party, 1, 0.0, true, 10).await;
    progress(&pool, party, 4, 600.0, false, 30).await;
    let shows_only = Access::limited(Some(vec![1]), None);
    let next = history::up_next(&pool, party, &shows_only, 10)
        .await
        .unwrap();
    assert_eq!(picks(&next), vec![(2, "next")]);
    let watched = history::watched(&pool, party, &shows_only, 10)
        .await
        .unwrap();
    assert_eq!(picks(&watched), vec![(1, "watched")]);
}

// Adversarial review: edge cases found to fail on main.

#[tokio::test]
async fn a_replaced_file_keeps_the_partys_place_as_it_keeps_each_members() {
    let (pool, alice, _) = setup().await;
    let party = create(&pool, alice, "Us").await.unwrap().unwrap();
    // Partway through the film together, and so on Alice's own as well.
    progress(&pool, party, 4, 600.0, false, 30).await;
    sqlx::query(
        "INSERT INTO playback_progress (user_id, file_id, position_seconds, updated_at)
         VALUES (?, 4, 600, 30)",
    )
    .bind(alice)
    .execute(&pool)
    .await
    .unwrap();
    // An upgrade replaces the film's file, as `upgrades::retiring` does: the new file takes
    // over the old one's progress and the old one goes missing.
    sqlx::raw_sql(
        "INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
             first_seen_generation, seen_generation)
             VALUES (5, 2, 'Film/film.2160p.mkv', 2, 0, 1, 2, 2);
         UPDATE media_files SET missing_since = 40 WHERE id = 4;",
    )
    .execute(&pool)
    .await
    .unwrap();
    {
        let mut conn = pool.acquire().await.unwrap();
        crate::library::carry_progress(&mut conn, 4, 5, true)
            .await
            .unwrap();
    }
    let own: f64 = sqlx::query_scalar(
        "SELECT position_seconds FROM playback_progress WHERE user_id = ? AND file_id = 5",
    )
    .bind(alice)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(own, 600.0, "Alice's own place goes on in the new file");
    let next = history::up_next(&pool, party, &Access::everything(), 10)
        .await
        .unwrap();
    assert_eq!(
        picks(&next),
        vec![(5, "resume")],
        "the party's place goes on in the new file too"
    );
}

#[test]
fn a_party_name_that_shows_nothing_is_refused() {
    // Zero-width space, word joiners, a byte-order mark, a left-to-right mark: none is a
    // control character or whitespace to Rust, and none shows anything.
    for invisible in ["\u{200B}", "\u{2060}\u{2060}", "\u{FEFF}", "\u{200E}"] {
        assert!(clean_name(invisible).is_err(), "{invisible:?}");
    }
}

#[test]
fn a_name_with_something_to_show_keeps_its_invisible_joiners() {
    // A family emoji is people joined by zero-width joiners; a name with it shows something.
    assert!(clean_name("Movie night \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}").is_ok());
    assert!(clean_name("\u{200B}Us\u{200B}").is_ok());
}

/// A file numbered as the party's next episode whose name gives another episode's title isn't
/// what it watches next: the episode's own file is.
#[tokio::test]
async fn next_up_passes_over_a_file_titled_as_another_episode() {
    let (pool, alice, _) = setup().await;
    sqlx::raw_sql(
        "INSERT INTO tmdb_series (tmdb_id, name, fetched_at) VALUES (10, 'Show', 0);
         UPDATE series SET match_tmdb_id = 10;
         INSERT INTO tmdb_episodes (series_tmdb_id, season, episode, tmdb_id, name) VALUES
             (10, 1, 2, 102, 'Two Roads Diverge'), (10, 1, 5, 105, 'Five Lanterns Lit');
         UPDATE media_files SET rel_path = 'Show/Show - S01E02 - Five Lanterns Lit.mkv'
             WHERE id = 2;
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, series_id,
             season, episode, first_seen_generation, seen_generation) VALUES
             (5, 1, 'Show/Show - S01E02 - Two Roads Diverge.mkv', 1, 0, 1, 1, 2, 1, 1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let party = create(&pool, alice, "Us").await.unwrap().unwrap();
    progress(&pool, party, 1, 0.0, true, 10).await;
    let next = history::up_next(&pool, party, &Access::everything(), 10)
        .await
        .unwrap();
    assert_eq!(picks(&next), vec![(5, "next")]);
}
