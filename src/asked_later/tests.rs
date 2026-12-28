use super::*;
use crate::db;
use crate::deezer::testing as fake;
use crate::musicbrainz::testing as mb_fake;

const NOW: i64 = 1_000_000;

struct Rig {
    pool: SqlitePool,
    deezer: deezer::Client,
    alice: i64,
}

async fn rig() -> Rig {
    let pool = db::open_in_memory().await;
    let alice = crate::auth::testing::user(&pool, "alice", false).await.id;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (4, 'music', 'music', '/music');
         INSERT INTO settings (name, value, updated_at) VALUES ('MELETE_DEEZER_SEARCH', 'on', 0);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (deezer, _) = fake::start().await;
    Rig {
        pool,
        deezer,
        alice,
    }
}

fn new(kind: &str, id: i64) -> NewRequest {
    NewRequest {
        kind: kind.into(),
        deezer_id: Some(id),
        ..NewRequest::default()
    }
}

async fn client(busy: usize) -> Arc<musicbrainz::Client> {
    Arc::new(mb_fake::start(busy).await.0)
}

impl Rig {
    async fn keep(&self, new: &NewRequest, now: i64) -> LookedUp {
        let called = ("OK Computer".to_owned(), Some("Radiohead".to_owned()));
        let kept = keep(&self.pool, self.alice, new, called, now).await;
        kept.unwrap().unwrap()
    }

    async fn next(&self, mb: &Arc<musicbrainz::Client>, now: i64) -> bool {
        next(
            &self.pool,
            &self.deezer,
            mb,
            &fulfil::Sources::default(),
            now,
        )
        .await
        .unwrap()
    }

    async fn left(&self) -> Vec<LookedUp> {
        list(&self.pool, self.alice).await.unwrap()
    }

    async fn asked(&self) -> Vec<(i64, Option<String>, String)> {
        sqlx::query_as("SELECT user_id, mb_release_group_id, state FROM requests")
            .fetch_all(&self.pool)
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn its_looked_up_until_musicbrainz_answers_then_asked_for_as_its_asker() {
    let rig = rig().await;
    let kept = rig.keep(&new("album", fake::OK_COMPUTER), NOW).await;
    assert_eq!(
        (kept.state.as_str(), kept.tries, kept.next_at),
        ("looking_up", 1, Some(NOW + 30))
    );
    // Busy for good.
    let busy = client(usize::MAX).await;
    assert!(!rig.next(&busy, NOW + 29).await, "not due yet");
    let mut now = NOW + 30;
    for (tries, after) in [(2, 120), (3, 300), (4, 900), (5, 3600), (6, 3600)] {
        assert!(rig.next(&busy, now).await);
        let left = &rig.left().await[0];
        assert_eq!((left.tries, left.next_at), (tries, Some(now + after)));
        now += after;
    }
    assert!(rig.asked().await.is_empty());

    let mb = client(0).await;
    // Off: nothing is asked of either service, and it's kept.
    let turn = async |value: &str| {
        sqlx::query("UPDATE settings SET value = ? WHERE name = 'MELETE_DEEZER_SEARCH'")
            .bind(value)
            .execute(&rig.pool)
            .await
            .unwrap();
    };
    turn("off").await;
    assert!(!rig.next(&mb, now).await);
    turn("on").await;
    assert!(rig.next(&mb, now).await);
    let group = Some(mb_fake::OK_COMPUTER.to_owned());
    assert_eq!(rig.asked().await, [(rig.alice, group, "requested".into())]);
    assert!(rig.left().await.is_empty());

    // Asked for already by the time it's found: just as well.
    rig.keep(&new("album", fake::OK_COMPUTER), now).await;
    assert!(rig.next(&mb, now + 30).await);
    assert!(rig.left().await.is_empty());
    assert_eq!(rig.asked().await.len(), 1);
}

#[tokio::test]
async fn whats_given_up_says_why_and_can_be_asked_for_again() {
    let rig = rig().await;
    let mb = client(0).await;
    let unsure = new("artist", fake::OTHER_RADIOHEAD);
    rig.keep(&unsure, NOW).await;
    assert!(rig.next(&mb, NOW + 30).await);
    let left = &rig.left().await[0];
    assert_eq!((left.state.as_str(), left.next_at), ("given_up", None));
    assert!(
        left.why
            .as_ref()
            .unwrap()
            .contains("can't be told for sure")
    );
    assert!(!rig.next(&mb, NOW + 9999).await, "not tried again");
    assert!(rig.asked().await.is_empty());
    let again = rig.keep(&unsure, NOW + 10_000).await;
    assert_eq!(
        (again.state.as_str(), again.tries, again.id),
        ("looking_up", 1, left.id)
    );

    let busy = client(usize::MAX).await;
    assert!(rig.next(&busy, NOW + 10_000 + KEPT_FOR).await);
    let left = &rig.left().await[0];
    assert!(left.why.as_ref().unwrap().contains("three days"));
}

#[tokio::test]
async fn one_taken_back_is_its_askers_to_take_and_isnt_asked_for() {
    let rig = rig().await;
    let bob = crate::auth::testing::user(&rig.pool, "bob", false).await.id;
    let kept = rig.keep(&new("album", fake::OK_COMPUTER), NOW).await;
    assert!(list(&rig.pool, bob).await.unwrap().is_empty());
    assert!(!take_back(&rig.pool, kept.id, bob).await.unwrap());
    assert!(take_back(&rig.pool, kept.id, rig.alice).await.unwrap());
    let mb = client(0).await;
    assert!(!rig.next(&mb, NOW + 9999).await);
    assert!(rig.asked().await.is_empty());
}

#[tokio::test]
async fn a_user_can_have_only_so_many_waiting() {
    let rig = rig().await;
    for id in 1..=MOST {
        rig.keep(&new("album", id), NOW).await;
    }
    let called = ("One more".to_owned(), None);
    let more = keep(&rig.pool, rig.alice, &new("album", MOST + 1), called, NOW).await;
    assert!(matches!(more.unwrap(), Err(Refused::Conflict(_))));
    let again = rig.keep(&new("album", 1), NOW + 5).await;
    assert_eq!(again.asked_at, NOW + 5, "one listed already can be again");
}

/// Finds what's due as the worker does, up to when it's asked for.
async fn found(rig: &Rig, mb: &musicbrainz::Client, id: i64) -> (Due, NewRequest) {
    let due = by_id(&rig.pool, id).await.unwrap().unwrap();
    let new = serde_json::from_str(&due.request).unwrap();
    let user = due.user.clone().into();
    let new = find(&rig.pool, Some(&rig.deezer), Some(mb), &user, new, PATIENCE).await;
    (due, new.unwrap().unwrap())
}

async fn finish(rig: &Rig, mb: &musicbrainz::Client, (due, new): (Due, NewRequest)) {
    let sources = fulfil::Sources::default();
    musicbrainz::for_someone(due.ask(&rig.pool, mb, &sources, new))
        .await
        .unwrap();
}

#[tokio::test]
async fn one_taken_back_or_asked_for_again_while_its_looked_up_isnt_asked_for_from_before() {
    let rig = rig().await;
    let mb = client(0).await;
    let album = new("album", fake::OK_COMPUTER);
    let kept = rig.keep(&album, NOW).await;
    let looked_up = found(&rig, &mb, kept.id).await;
    assert!(take_back(&rig.pool, kept.id, rig.alice).await.unwrap());
    // Someone else's comes next: its id is another, so it's never taken for the first.
    let bob = crate::auth::testing::user(&rig.pool, "bob", false).await.id;
    let called = ("Kid A".to_owned(), None);
    let theirs = keep(&rig.pool, bob, &new("album", 16), called, NOW).await;
    let theirs = theirs.unwrap().unwrap();
    assert_ne!(theirs.id, kept.id);
    finish(&rig, &mb, looked_up).await;
    assert!(rig.asked().await.is_empty());
    assert_eq!(list(&rig.pool, bob).await.unwrap(), [theirs]);

    // Asked for again with another choice: the earlier one isn't asked for, and this one waits.
    let kept = rig.keep(&album, NOW).await;
    let looked_up = found(&rig, &mb, kept.id).await;
    let chosen = NewRequest {
        search_now: Some(false),
        ..album
    };
    rig.keep(&chosen, NOW).await;
    finish(&rig, &mb, looked_up).await;
    assert!(rig.asked().await.is_empty());
    assert_eq!(rig.left().await[0].state, "looking_up");
    // Nor does giving up the earlier one touch it.
    let earlier = Due {
        request: "old".into(),
        ..by_id(&rig.pool, kept.id).await.unwrap().unwrap()
    };
    earlier.give_up(&rig.pool, "why").await.unwrap();
    assert_eq!(rig.left().await[0].why, None);
}

#[tokio::test]
async fn an_admin_no_more_gets_neither_their_choice_nor_approval() {
    let rig = rig().await;
    let mb = client(0).await;
    let admin = |on: i64| {
        sqlx::query("UPDATE users SET is_admin = ? WHERE id = ?")
            .bind(on)
            .bind(rig.alice)
            .execute(&rig.pool)
    };
    admin(1).await.unwrap();
    let chosen = NewRequest {
        library_id: Some(4),
        ..new("album", fake::OK_COMPUTER)
    };
    let kept = rig.keep(&chosen, NOW).await;
    let looked_up = found(&rig, &mb, kept.id).await;
    admin(0).await.unwrap();
    finish(&rig, &mb, looked_up).await;
    assert!(rig.asked().await.is_empty());
    assert_eq!(rig.left().await[0].state, "given_up");
}

#[tokio::test]
async fn an_admins_artist_is_approved_even_when_musicbrainz_gets_busy_halfway() {
    let rig = rig().await;
    sqlx::query("UPDATE users SET is_admin = 1")
        .execute(&rig.pool)
        .await
        .unwrap();
    let busy = Arc::new(std::sync::Mutex::new(0));
    let (mb, _) = mb_fake::start_with(busy.clone()).await;
    let artist = NewRequest {
        library_id: Some(4),
        search_now: Some(false),
        ..new("artist", fake::RADIOHEAD)
    };
    let kept = rig.keep(&artist, NOW).await;
    let looked_up = found(&rig, &mb, kept.id).await;
    *busy.lock().unwrap() = usize::MAX;
    finish(&rig, &mb, looked_up).await;
    let states: Vec<String> = sqlx::query_scalar("SELECT state FROM requests")
        .fetch_all(&rig.pool)
        .await
        .unwrap();
    assert_eq!(states, ["approved"]);
    let library: Option<i64> = sqlx::query_scalar("SELECT library_id FROM wanted_artists")
        .fetch_one(&rig.pool)
        .await
        .unwrap();
    assert_eq!(library, Some(4));
    assert!(rig.left().await.is_empty());
}

#[tokio::test]
async fn a_request_musicbrainz_fails_partway_isnt_left_half_made() {
    let rig = rig().await;
    let mb = client(usize::MAX).await;
    let admin = crate::auth::testing::user(&rig.pool, "root", true).await;
    let artist = NewRequest {
        kind: "artist".into(),
        mb_artist_id: Some(mb_fake::RADIOHEAD.into()),
        ..NewRequest::default()
    };
    let made = requests::create(&rig.pool, None, Some(&mb), &admin, artist).await;
    assert!(made.is_err(), "its albums couldn't be read");
    assert!(rig.asked().await.is_empty());
}
