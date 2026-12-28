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

impl Rig {
    async fn keep(&self, new: &NewRequest, now: i64) -> LookedUp {
        let called = ("OK Computer".to_owned(), Some("Radiohead".to_owned()));
        let kept = keep(&self.pool, self.alice, new, called, now).await;
        kept.unwrap().unwrap()
    }

    async fn next(&self, mb: &musicbrainz::Client, now: i64) -> bool {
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
    let (busy, _) = mb_fake::start(usize::MAX).await;
    assert!(!rig.next(&busy, NOW + 29).await, "not due yet");
    let mut now = NOW + 30;
    for (tries, after) in [(2, 120), (3, 300), (4, 900), (5, 3600), (6, 3600)] {
        assert!(rig.next(&busy, now).await);
        let left = &rig.left().await[0];
        assert_eq!((left.tries, left.next_at), (tries, Some(now + after)));
        now += after;
    }
    assert!(rig.asked().await.is_empty());

    let (mb, _) = mb_fake::start(0).await;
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
    let (mb, _) = mb_fake::start(0).await;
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

    let (busy, _) = mb_fake::start(usize::MAX).await;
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
    let (mb, _) = mb_fake::start(0).await;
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
}
