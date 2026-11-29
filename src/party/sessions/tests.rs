use super::*;

/// Alice and Bob each on a device, and a series with two episodes on disk.
async fn setup() -> (SqlitePool, (i64, i64), (i64, i64)) {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'shows', 'shows', '/s');
         INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (1, 1, 'Show', 'Show', 1);
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, series_id,
             season, episode, first_seen_generation, seen_generation) VALUES
             (1, 1, 'Show/e1.mkv', 1, 0, 1, 1, 1, 1, 1),
             (2, 1, 'Show/e2.mkv', 1, 0, 1, 1, 2, 1, 1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let device = |name: &'static str| {
        let pool = pool.clone();
        async move {
            let user = crate::auth::testing::user(&pool, name, false).await;
            let (token, _) =
                crate::auth::issue_token(&pool, user.id, crate::auth::TokenKind::Session, name)
                    .await
                    .unwrap();
            (user.id, token)
        }
    };
    let alice = device("alice").await;
    let bob = device("bob").await;
    (pool, alice, bob)
}

const FIRST: State = State {
    file_id: 1,
    position_ms: 0,
    playing: false,
};

#[tokio::test]
async fn its_maker_opens_a_party_where_it_got_to_and_the_others_join_it() {
    let (pool, alice, bob) = setup().await;
    let everything = Access::everything();
    let party = super::super::create(&pool, alice.0, "Us")
        .await
        .unwrap()
        .unwrap();

    // Nothing watched yet: it opens on what's chosen, and nowhere else.
    assert!(matches!(
        open(&pool, alice, party, &everything, (None, None))
            .await
            .unwrap(),
        Err(Refused::Invalid(_))
    ));
    assert_eq!(
        open(&pool, bob, party, &everything, (Some(FIRST), None))
            .await
            .unwrap(),
        Err(Refused::NotFound)
    );
    let session = open(&pool, alice, party, &everything, (Some(FIRST), None))
        .await
        .unwrap()
        .unwrap();
    // Opening it again, it's the same session.
    assert_eq!(
        open(&pool, alice, party, &everything, (None, None))
            .await
            .unwrap(),
        Ok(session)
    );
    assert_eq!(
        watching_together(&pool, alice.1, 1).await.unwrap(),
        Some(party)
    );
    assert_eq!(watching_together(&pool, alice.1, 2).await.unwrap(), None);
    assert_eq!(watching_together(&pool, bob.1, 1).await.unwrap(), None);

    // Bob joins by its code, as anyone joins a watch party: it's listed for him from then on.
    assert!(session_for(&pool, bob.0, party).await.unwrap().is_none());
    crate::watch_party::join(&pool, bob.1, session)
        .await
        .unwrap();
    let open_now = session_for(&pool, bob.0, party).await.unwrap().unwrap();
    assert_eq!(
        (open_now.id, open_now.file_id, open_now.devices),
        (session, 1, 2)
    );
    assert_eq!(super::super::list(&pool, bob.0).await.unwrap().len(), 1);
    assert_eq!(
        watching_together(&pool, bob.1, 1).await.unwrap(),
        Some(party)
    );

    // Only its maker closes it. Closed, it reopens paused where its history picks up.
    assert_eq!(
        close(&pool, bob.0, party).await.unwrap(),
        Err(Refused::NotOwner)
    );
    history::record(&pool, party, 1, None, Some(1500.0))
        .await
        .unwrap();
    history::record(&pool, party, 2, Some(42.5), None)
        .await
        .unwrap();
    close(&pool, alice.0, party).await.unwrap().unwrap();
    assert!(of(&pool, party).await.unwrap().is_none());
    assert_eq!(
        close(&pool, alice.0, party).await.unwrap(),
        Err(Refused::NotFound)
    );
    let again = open(&pool, alice, party, &everything, (None, None))
        .await
        .unwrap()
        .unwrap();
    let (file, position, playing): (i64, i64, bool) =
        sqlx::query_as("SELECT file_id, position_ms, playing FROM watch_parties WHERE id = ?")
            .bind(again)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((file, position, playing), (2, 42500, false));
    // Bob isn't in this session until he joins it.
    assert_eq!(watching_together(&pool, bob.1, 2).await.unwrap(), None);
}

#[tokio::test]
async fn a_session_ends_when_everyone_leaves_and_the_party_stays() {
    let (pool, alice, _) = setup().await;
    let everything = Access::everything();
    let party = super::super::create(&pool, alice.0, "Us")
        .await
        .unwrap()
        .unwrap();
    let session = open(&pool, alice, party, &everything, (Some(FIRST), None))
        .await
        .unwrap()
        .unwrap();
    history::record(&pool, party, 1, Some(300.0), None)
        .await
        .unwrap();
    crate::watch_party::leave(&pool, alice.1, session)
        .await
        .unwrap();
    assert!(of(&pool, party).await.unwrap().is_none());
    let party_now = super::super::one(&pool, alice.0, party)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(party_now.name, "Us");
    assert_eq!(
        history::position(&pool, party, 1).await.unwrap(),
        Some(300.0)
    );
    // Deleting the party ends a session it has open.
    open(&pool, alice, party, &everything, (None, None))
        .await
        .unwrap()
        .unwrap();
    super::super::delete(&pool, alice.0, party)
        .await
        .unwrap()
        .unwrap();
    let sessions: i64 = sqlx::query_scalar("SELECT count(*) FROM watch_parties")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(sessions, 0);
}

#[tokio::test]
async fn the_history_keeps_how_far_in_and_once_watched_starts_over() {
    let (pool, alice, _) = setup().await;
    let party = super::super::create(&pool, alice.0, "Us")
        .await
        .unwrap()
        .unwrap();
    history::record(&pool, party, 1, Some(600.0), Some(1500.0))
        .await
        .unwrap();
    history::record(&pool, party, 1, Some(900.0), None)
        .await
        .unwrap();
    let watched = history::watched(&pool, party, &Access::everything(), 10)
        .await
        .unwrap();
    assert_eq!(
        (
            watched[0].kind.as_str(),
            watched[0].position_seconds,
            watched[0].duration_seconds
        ),
        ("started", 900.0, Some(1500.0))
    );
    history::record(&pool, party, 1, None, None).await.unwrap();
    // Played again partway, it stays watched and shows where the party is in it.
    history::record(&pool, party, 1, Some(60.0), None)
        .await
        .unwrap();
    let watched = history::watched(&pool, party, &Access::everything(), 10)
        .await
        .unwrap();
    assert_eq!(
        (watched[0].kind.as_str(), watched[0].position_seconds),
        ("watched", 60.0)
    );
}

#[tokio::test]
async fn joining_a_session_that_just_ended_says_so_rather_than_failing() {
    let (pool, alice, bob) = setup().await;
    let everything = Access::everything();
    let party = super::super::create(&pool, alice.0, "Us")
        .await
        .unwrap()
        .unwrap();
    open(&pool, alice, party, &everything, (Some(FIRST), None))
        .await
        .unwrap()
        .unwrap();
    let session = of(&pool, party).await.unwrap().unwrap();
    // Ended in between: everyone left, or its maker closed it.
    close(&pool, alice.0, party).await.unwrap().unwrap();
    assert!(!join(&pool, bob.1, &session).await.unwrap());
}
