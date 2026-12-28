use super::super::testing;
use super::*;
use crate::db;

const DAY: i64 = 24 * 3600;
const NOW: i64 = 100 * DAY;

async fn turn(pool: &SqlitePool, search: &str, pictures: &str) {
    for (name, value) in [
        ("MELETE_DEEZER_SEARCH", search),
        ("MELETE_DEEZER_PICTURES", pictures),
    ] {
        sqlx::query("INSERT OR REPLACE INTO settings (name, value, updated_at) VALUES (?, ?, 0)")
            .bind(name)
            .bind(value)
            .execute(pool)
            .await
            .unwrap();
    }
}

fn picture() -> Picture {
    Picture::named(testing::PICTURE).unwrap()
}

fn numbered(n: i64) -> Picture {
    Picture::named(&format!("cover-{n:032x}")).unwrap()
}

#[test]
fn only_deezers_hashes_are_pictures() {
    let hash = "a0b05276a5231399968dffaa1a6b4cf0";
    let at = |of: &str, hash: &str| {
        Picture::at(&format!(
            "https://cdn-images.dzcdn.net/images/{of}/{hash}/250x250-000000-80-0-0.jpg"
        ))
    };
    assert_eq!(
        at("cover", hash).unwrap().url(),
        format!("/api/v1/music/deezer-pictures/cover-{hash}")
    );
    assert!(at("artist", hash).is_some());
    assert_eq!(at("artist", ""), None, "how Deezer says there's none");
    assert_eq!(at("playlist", hash), None);
    for name in [
        "cover-../../../../../../../../../../x",
        "cover-A0B05276A5231399968DFFAA1A6B4CF0",
        "cover-a0b0",
        "cover",
        "",
        "../cover-a0b05276a5231399968dffaa1a6b4cf0",
    ] {
        assert_eq!(Picture::named(name), None, "{name}");
    }
}

#[tokio::test]
async fn offered_and_served_only_while_on_and_only_to_whom_a_search_listed_it() {
    let pool = db::open_in_memory().await;
    let alice = crate::auth::testing::user(&pool, "alice", false).await.id;
    let bob = crate::auth::testing::user(&pool, "bob", false).await.id;
    let all = HashSet::from([picture()]);
    for (search, pictures) in [("off", "off"), ("on", "off"), ("off", "on")] {
        turn(&pool, search, pictures).await;
        let offered = offer(&pool, &all, alice, NOW).await.unwrap();
        assert!(offered.is_empty(), "search {search}, pictures {pictures}");
        assert!(!remembered(&pool, &picture()).await.unwrap());
    }
    turn(&pool, "on", "on").await;
    assert_eq!(offer(&pool, &all, alice, NOW).await.unwrap(), all);
    let served = async |user, now| servable(&pool, &picture(), user, now).await.unwrap();
    assert!(served(alice, NOW).await);
    assert!(!served(bob, NOW).await, "no search of theirs listed it");
    assert!(!served(alice, NOW + SERVED_FOR + 1).await);

    // One that couldn't be had is left a day, for whom it couldn't be had.
    missed(&pool, &picture(), alice, NOW).await.unwrap();
    assert!(!served(alice, NOW + 1).await);
    assert!(offer(&pool, &all, alice, NOW + 1).await.unwrap().is_empty());
    assert_eq!(offer(&pool, &all, bob, NOW + 1).await.unwrap(), all);
    let later = NOW + MISS_FOR + 1;
    assert_eq!(offer(&pool, &all, alice, later).await.unwrap(), all);
    turn(&pool, "on", "off").await;
    assert!(!served(bob, NOW + 1).await, "off: not served");
}

#[tokio::test]
async fn pictures_past_their_time_or_beyond_the_most_go_with_their_files() {
    let pool = db::open_in_memory().await;
    let alice = crate::auth::testing::user(&pool, "alice", false).await.id;
    let covers = tempfile::tempdir().unwrap();
    turn(&pool, "on", "on").await;
    let keep = |p: &Picture| {
        std::fs::create_dir_all(p.folder(covers.path())).unwrap();
        std::fs::write(p.folder(covers.path()).join("cover.img"), b"x").unwrap();
    };
    let here = |p: &Picture| p.folder(covers.path()).exists();
    let old = numbered(9999);
    offer(&pool, &HashSet::from([old.clone()]), alice, NOW)
        .await
        .unwrap();
    let many: HashSet<Picture> = (0..MOST).map(numbered).collect();
    offer(&pool, &many, alice, NOW + 1).await.unwrap();
    let theirs = covers.path().join("deezer-search/something else");
    std::fs::create_dir_all(&theirs).unwrap();
    for p in [&old, &numbered(0), &picture()] {
        keep(p);
    }
    assert_eq!(prune(&pool, covers.path(), NOW + 2).await.unwrap(), 2);
    assert!(!here(&old), "the one listed longest ago is over the most");
    assert!(!here(&picture()), "a file nothing remembers");
    assert!(here(&numbered(0)) && theirs.exists());

    let late = NOW + 2 + SERVED_FOR;
    assert_eq!(prune(&pool, covers.path(), late).await.unwrap(), 1);
    assert!(!here(&numbered(0)));

    offer(&pool, &many, alice, late).await.unwrap();
    keep(&numbered(0));
    turn(&pool, "on", "off").await;
    assert_eq!(prune(&pool, covers.path(), late).await.unwrap(), 1);
    assert!(!remembered(&pool, &numbered(0)).await.unwrap(), "all go");
}

#[tokio::test]
async fn a_picture_is_fetched_by_its_hash_and_only_a_picture_is_taken() {
    let (client, log) = testing::start().await;
    let bytes = client.picture(&picture()).await.unwrap();
    assert_eq!(bytes.as_deref(), Some(testing::JPEG));
    assert_eq!(
        testing::asked(&log),
        [format!(
            "images/{}/500x500-000000-80-0-0.jpg",
            testing::PICTURE.replace('-', "/")
        )]
    );
    let of = |name| Picture::named(name).unwrap();
    for none in [testing::NOT_A_PICTURE, testing::NO_PICTURE] {
        assert_eq!(client.picture(&of(none)).await.unwrap(), None, "{none}");
    }
    let err = client.picture(&of(testing::BROKEN_PICTURE)).await;
    assert!(!err.unwrap_err().to_string().contains("127.0.0.1"));
}
