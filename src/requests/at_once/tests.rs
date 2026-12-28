use super::*;
use crate::book_requests::{self, NewBookRequest};
use crate::db;

async fn libraries(pool: &SqlitePool) {
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES
             (1, 'books', 'books', '/b'), (2, 'comics', 'comics', '/c'), (3, 'more', 'comics', '/d')",
    )
    .execute(pool)
    .await
    .unwrap();
}

fn asked(kind: &str, title: &str, manga: Option<bool>) -> NewBookRequest {
    NewBookRequest {
        kind: kind.into(),
        title: title.into(),
        author: (kind == "book").then(|| "Some One".into()),
        manga,
        ..NewBookRequest::default()
    }
}

async fn ask(pool: &SqlitePool, user: &User, new: NewBookRequest) -> RequestView {
    let access = crate::access::Access::everything();
    book_requests::create(pool, user, &access, new)
        .await
        .unwrap()
        .unwrap()
}

/// A series' request, straight into the table: TMDB says what is anime when it's asked for.
async fn series(pool: &SqlitePool, user: &User, tmdb_id: i64, anime: bool) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO requests (user_id, kind, tmdb_id, title, anime, state, created_at)
         VALUES (?, 'series', ?, 'x', ?, 'requested', 0) RETURNING id",
    )
    .bind(user.id)
    .bind(tmdb_id)
    .bind(anime)
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn only_the_kinds_chosen_go_through() {
    let pool = db::open_in_memory().await;
    libraries(&pool).await;
    let alice = crate::auth::testing::user(&pool, "alice", false).await;
    let bob = crate::auth::testing::user(&pool, "bob", false).await;
    assert!(
        let_through(&pool, alice.id, &["books", "anime"])
            .await
            .unwrap()
    );

    let through = ask(&pool, &alice, asked("book", "One", None)).await;
    assert_eq!(through.state, "approved");
    assert_eq!(through.waits_because, None);
    // Not one of the kinds: it simply waits, with nothing to explain.
    let waits = ask(&pool, &alice, asked("comic", "Two", None)).await;
    assert_eq!(
        (waits.state.as_str(), waits.waits_because),
        ("requested", None)
    );
    let others = ask(&pool, &bob, asked("book", "Three", None)).await;
    assert_eq!(
        others.state, "requested",
        "another person's choice isn't theirs"
    );

    let anime = series(&pool, &alice, 1, true).await;
    let plain = series(&pool, &alice, 2, false).await;
    assert!(goes_through(&pool, &alice, anime).await.unwrap());
    assert!(!goes_through(&pool, &alice, plain).await.unwrap());
}

#[tokio::test]
async fn everything_is_a_setting_of_its_own() {
    let pool = db::open_in_memory().await;
    let admin = crate::auth::testing::user(&pool, "admin", true).await;
    let alice = crate::auth::testing::user(&pool, "alice", false).await;
    let now = |everyone: Vec<LetThrough>, id: i64| {
        let one = everyone.into_iter().find(|u| u.id == id).unwrap();
        (one.requests_approved, one.approved_services)
    };
    let all = SERVICES.to_vec();
    assert_eq!(
        now(everyone(&pool).await.unwrap(), admin.id),
        (true, all.clone())
    );
    assert_eq!(
        now(everyone(&pool).await.unwrap(), alice.id),
        (false, vec![])
    );

    let_through(&pool, alice.id, &["manga", "movies"])
        .await
        .unwrap();
    let some = now(everyone(&pool).await.unwrap(), alice.id);
    assert_eq!(some, (false, vec!["movies", "manga"]));
    let_through(&pool, alice.id, &SERVICES).await.unwrap();
    assert_eq!(now(everyone(&pool).await.unwrap(), alice.id), (true, all));
    // Taking one away leaves the others, and none of "everything".
    let_through(&pool, alice.id, &SERVICES[1..]).await.unwrap();
    let less = now(everyone(&pool).await.unwrap(), alice.id);
    assert_eq!(less, (false, SERVICES[1..].to_vec()));
    let_through(&pool, alice.id, &[]).await.unwrap();
    assert_eq!(
        now(everyone(&pool).await.unwrap(), alice.id),
        (false, vec![])
    );
    assert!(!let_through(&pool, 999, &["movies"]).await.unwrap());
}

#[tokio::test]
async fn one_that_should_have_gone_through_says_why_it_waits() {
    let pool = db::open_in_memory().await;
    libraries(&pool).await;
    let admin = crate::auth::testing::user(&pool, "admin", true).await;
    let why = "there's more than one comics library; choose one, or set where approved manga go";
    let first = ask(&pool, &admin, asked("comic", "One", Some(true))).await;
    assert_eq!(first.state, "requested");
    assert_eq!(first.waits_because.as_deref(), Some(why));

    // Once it's decided, either way, there's nothing left to say.
    let chosen = Choice {
        library_id: Some(2),
        ..Choice::default()
    };
    book_requests::approve_request(&pool, first.id, Some(admin.id), &chosen)
        .await
        .unwrap()
        .unwrap();
    let now = get(&pool, first.id).await.unwrap().unwrap();
    assert_eq!((now.state.as_str(), now.waits_because), ("approved", None));

    let second = ask(&pool, &admin, asked("comic", "Two", Some(true))).await;
    assert!(second.waits_because.is_some());
    let declined = decline(&pool, second.id, &admin, "not now")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(declined.waits_because, None);
}
