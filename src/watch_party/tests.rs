use super::*;

/// Two users each signed in on a device, and two present files (a film and an episode).
async fn setup() -> (SqlitePool, (i64, i64), (i64, i64)) {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'films', 'movies', '/f');
         INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (1, 1, 'A', 'A', 1);
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
             first_seen_generation, seen_generation)
             VALUES (1, 1, 'A/a.mkv', 1, 0, 1, 1, 1), (2, 1, 'A/b.mkv', 1, 0, 1, 1, 1),
                    (3, 1, 'A/c.mkv', 1, 0, 1, 1, 1);
         UPDATE media_files SET missing_since = 5 WHERE id = 3;",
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
    let host = device("alice").await;
    let friend = device("bob").await;
    (pool, host, friend)
}

const FILM: State = State {
    file_id: 1,
    position_ms: 0,
    playing: true,
};

#[tokio::test]
async fn a_party_plays_in_step_and_only_its_host_changes_what_plays() {
    let (pool, host, friend) = setup().await;
    let id = start(&pool, host, &FILM, Some(8_000_000))
        .await
        .unwrap()
        .unwrap();
    let party = one(&pool, host.1, id).await.unwrap().unwrap();
    assert_eq!(party["guest_max_bitrate"], 8_000_000);
    let code = party["code"].as_str().unwrap().to_owned();
    // Typed loosely, the code still finds it.
    let loose = format!("{}-{}", &code[..3], code[3..].to_lowercase());
    assert_eq!(by_code(&pool, &loose).await.unwrap(), Some((id, 1)));
    assert_eq!(by_code(&pool, "ZZZZZZ").await.unwrap(), None);
    join(&pool, friend.1, id).await.unwrap();
    let party = one(&pool, friend.1, id).await.unwrap().unwrap();
    assert_eq!(party["members"].as_array().unwrap().len(), 2);
    assert_eq!(party["host"], "alice");

    // The friend pauses and seeks; a change against an older version is refused.
    let paused = State {
        position_ms: 60_000,
        playing: false,
        ..FILM
    };
    assert_eq!(set(&pool, friend, id, 1, &paused).await.unwrap(), Ok(()));
    assert_eq!(
        set(&pool, host, id, 1, &FILM).await.unwrap(),
        Err(Refused::Stale)
    );
    let party = one(&pool, host.1, id).await.unwrap().unwrap();
    assert_eq!(
        (party["version"].clone(), party["playing"].clone()),
        (json!(2), json!(false))
    );
    assert_eq!(party["position_ms"], 60_000);

    // Only the host moves it on to another file, and only to one in the library.
    let next = State {
        file_id: 2,
        position_ms: 0,
        playing: true,
    };
    assert!(matches!(
        set(&pool, friend, id, 2, &next).await.unwrap(),
        Err(Refused::NotHost(_))
    ));
    let gone = State { file_id: 3, ..next };
    assert!(matches!(
        set(&pool, host, id, 2, &gone).await.unwrap(),
        Err(Refused::Invalid(_))
    ));
    assert_eq!(set(&pool, host, id, 2, &next).await.unwrap(), Ok(()));
    assert_eq!(
        one(&pool, friend.1, id).await.unwrap().unwrap()["file_id"],
        2
    );
}

#[tokio::test]
async fn only_the_host_ends_a_party_and_the_last_to_leave_ends_it_too() {
    let (pool, host, friend) = setup().await;
    let id = start(&pool, host, &FILM, None).await.unwrap().unwrap();
    join(&pool, friend.1, id).await.unwrap();
    assert!(matches!(
        end(&pool, (friend.0, friend.1, false), id).await.unwrap(),
        Err(Refused::NotHost(_))
    ));
    // An admin may end anyone's.
    assert_eq!(
        end(&pool, (friend.0, friend.1, true), id).await.unwrap(),
        Ok(())
    );
    assert!(for_device(&pool, host.1).await.unwrap().is_empty());

    let id = start(&pool, host, &FILM, None).await.unwrap().unwrap();
    join(&pool, friend.1, id).await.unwrap();
    assert!(leave(&pool, host.1, id).await.unwrap());
    assert_eq!(
        one(&pool, friend.1, id).await.unwrap().unwrap()["members"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(leave(&pool, friend.1, id).await.unwrap());
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM watch_parties")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
    // A bad guest cap isn't taken.
    assert!(matches!(
        start(&pool, host, &FILM, Some(0)).await.unwrap(),
        Err(Refused::Invalid(_))
    ));
}

/// How far ahead of now the party's start is set, in ms.
async fn ahead(pool: &SqlitePool) -> i64 {
    let at: i64 = sqlx::query_scalar("SELECT position_at FROM watch_parties")
        .fetch_one(pool)
        .await
        .unwrap();
    at - now_ms()
}

#[tokio::test]
async fn a_paused_or_held_party_plays_again_three_seconds_ahead_and_a_pause_at_once() {
    let (pool, host, _) = setup().await;
    let id = start(&pool, host, &FILM, None).await.unwrap().unwrap();
    let paused = State {
        playing: false,
        ..FILM
    };
    set(&pool, host, id, 1, &paused).await.unwrap().unwrap();
    assert!(ahead(&pool).await <= 0, "a pause takes effect at once");
    set(&pool, host, id, 2, &FILM).await.unwrap().unwrap();
    let lead = ahead(&pool).await;
    assert!(
        (RESUME_LEAD_MS - 100..=RESUME_LEAD_MS).contains(&lead),
        "{lead}"
    );

    // Held for someone loading, then playing on once they're ready: a resume too.
    let me = (waits::Waiter::Device(host.1), "alice");
    waits::set(&pool, id, me, true).await.unwrap();
    assert!(ahead(&pool).await <= 0, "held at once");
    waits::set(&pool, id, me, false).await.unwrap();
    let lead = ahead(&pool).await;
    assert!(
        (RESUME_LEAD_MS - 100..=RESUME_LEAD_MS).contains(&lead),
        "{lead}"
    );
}

#[tokio::test]
async fn a_first_play_of_another_file_or_a_jump_while_playing_starts_a_moment_ahead() {
    let (pool, host, _) = setup().await;
    let id = start(&pool, host, &FILM, None).await.unwrap().unwrap();
    let paused = State {
        playing: false,
        ..FILM
    };
    set(&pool, host, id, 1, &paused).await.unwrap().unwrap();
    // Paused, the host moves the party on: the next file's first play, not a resume.
    let next = State {
        file_id: 2,
        position_ms: 0,
        playing: true,
    };
    set(&pool, host, id, 2, &next).await.unwrap().unwrap();
    let lead = ahead(&pool).await;
    assert!((300..=START_LEAD_MS).contains(&lead), "{lead}");
    // A jump while it plays.
    let jump = State {
        position_ms: 600_000,
        ..next
    };
    set(&pool, host, id, 3, &jump).await.unwrap().unwrap();
    let lead = ahead(&pool).await;
    assert!((300..=START_LEAD_MS).contains(&lead), "{lead}");
}

#[tokio::test]
async fn the_log_says_when_parties_and_guests_come_and_go_by_id_alone() {
    let (pool, host, friend) = setup().await;
    let log = crate::logging::testing::capture("info");
    let id = start(&pool, host, &FILM, None).await.unwrap().unwrap();
    join(&pool, friend.1, id).await.unwrap();
    let (invite, _) = guests::invite(&pool, host, id).await.unwrap().unwrap();
    let (pass, guest) = guests::accept(&pool, &invite, "Sam")
        .await
        .unwrap()
        .unwrap();
    guests::leave(&pool, guest.id).await.unwrap();
    let (invite, _) = guests::invite(&pool, host, id).await.unwrap().unwrap();
    let (_, sent) = guests::accept(&pool, &invite, "Kim")
        .await
        .unwrap()
        .unwrap();
    guests::send_away(&pool, host.1, id, sent.id)
        .await
        .unwrap()
        .unwrap();
    assert!(leave(&pool, friend.1, id).await.unwrap());
    end(&pool, (host.0, host.1, false), id)
        .await
        .unwrap()
        .unwrap();
    let text = log.written.text();
    let party = format!("party={id}");
    for (said, by) in [
        ("watch party started", format!("device={}", host.1)),
        ("joined a watch party", format!("device={}", friend.1)),
        (
            "a guest joined a watch party",
            format!("guest={}", guest.id),
        ),
        ("a guest left a watch party", format!("guest={}", guest.id)),
        ("a guest was sent away", format!("guest={}", sent.id)),
        ("left a watch party", format!("device={}", friend.1)),
        ("watch party ended", format!("device={}", host.1)),
    ] {
        assert!(
            text.lines()
                .any(|l| l.contains(said) && l.contains(&party) && l.contains(&by)),
            "{said} ({by}) in:\n{text}"
        );
    }
    // Ids only: no names, invites or passes.
    for (what, secret) in [
        ("a user's name", "alice"),
        ("another user's name", "bob"),
        ("a guest's name", "Sam"),
        ("another guest's name", "Kim"),
        ("an invite", invite.as_str()),
        ("a guest's pass", pass.as_str()),
    ] {
        assert!(!text.contains(secret), "{what} is in the log");
    }
}

#[tokio::test]
async fn a_party_follows_its_file_and_whats_next_to_the_files_that_take_their_place() {
    let (pool, host, _) = setup().await;
    let id = start(&pool, host, &FILM, None).await.unwrap().unwrap();
    let next = up_next::UpNext {
        file_id: 2,
        starts_at: now_ms() + 60_000,
    };
    up_next::set(&pool, host, id, Some(next))
        .await
        .unwrap()
        .unwrap();
    sqlx::raw_sql(
        "INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
             first_seen_generation, seen_generation)
             VALUES (4, 1, 'A/a2.mkv', 2, 0, 1, 2, 2), (5, 1, 'A/b2.mkv', 2, 0, 1, 2, 2);
         UPDATE media_files SET missing_since = 6 WHERE id IN (1, 2);",
    )
    .execute(&pool)
    .await
    .unwrap();
    {
        let mut conn = pool.acquire().await.unwrap();
        crate::library::carry_progress(&mut conn, 1, 4, true)
            .await
            .unwrap();
        crate::library::carry_progress(&mut conn, 2, 5, true)
            .await
            .unwrap();
    }
    let now: (i64, Option<i64>, i64) =
        sqlx::query_as("SELECT file_id, up_next_file_id, version FROM watch_parties WHERE id = ?")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(now, (4, Some(5), 2), "a new version, so every device hears");
}

#[tokio::test]
async fn positions_past_a_week_and_countdowns_to_no_real_time_are_refused() {
    let (pool, host, friend) = setup().await;
    let far = State {
        position_ms: MOST_POSITION_MS + 1,
        ..FILM
    };
    assert!(matches!(
        start(&pool, host, &far, None).await.unwrap(),
        Err(Refused::Invalid(_))
    ));
    let id = start(&pool, host, &FILM, None).await.unwrap().unwrap();
    join(&pool, friend.1, id).await.unwrap();
    assert!(matches!(
        set(&pool, friend, id, 1, &far).await.unwrap(),
        Err(Refused::Invalid(_))
    ));
    let a_week = State {
        position_ms: MOST_POSITION_MS,
        ..FILM
    };
    assert_eq!(set(&pool, friend, id, 1, &a_week).await.unwrap(), Ok(()));
    for starts_at in [-1, i64::MAX] {
        let next = up_next::UpNext {
            file_id: 2,
            starts_at,
        };
        assert!(
            matches!(
                up_next::set(&pool, host, id, Some(next)).await.unwrap(),
                Err(Refused::Invalid(_))
            ),
            "{starts_at}"
        );
    }
}

#[tokio::test]
async fn a_party_holding_a_far_off_countdown_from_before_still_reads_and_plays_on() {
    let (pool, host, friend) = setup().await;
    let id = start(&pool, host, &FILM, None).await.unwrap().unwrap();
    join(&pool, friend.1, id).await.unwrap();
    // Set before times were checked: as far off as an i64 goes.
    sqlx::query("UPDATE watch_parties SET up_next_file_id = 2, up_next_at = ? WHERE id = ?")
        .bind(i64::MAX)
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    let who = (waits::Waiter::Device(friend.1), "bob");
    waits::set(&pool, id, who, true).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    waits::set(&pool, id, who, false).await.unwrap();
    let seen = for_device(&pool, host.1).await.unwrap();
    assert_eq!(seen[0]["playing"], true, "{}", seen[0]);
}
