use super::*;
use crate::db;
use crate::deezer::testing as fake;
use crate::musicbrainz::testing as mb_fake;

async fn rig() -> (SqlitePool, i64) {
    let pool = db::open_in_memory().await;
    let user = crate::auth::testing::user(&pool, "alice", false).await.id;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (4, 'music', 'music', '/music');
         INSERT INTO music_artists (id, key, name) VALUES (1, 'radiohead', 'Radiohead');
         INSERT INTO music_albums (id, library_id, key, title, artist_name, artist_id, folder,
                 seen_generation)
             VALUES (7, 4, 'k', 'Ok computer', 'Radiohead', 1, 'Radiohead/OK Computer', 1);
         INSERT INTO wanted_songs (title, artist, source, added_at)
             VALUES ('paranoid android', 'RADIOHEAD', 'manual', 0);",
    )
    .execute(&pool)
    .await
    .unwrap();
    crate::search_keys::fill(&pool).await.unwrap();
    (pool, user)
}

async fn look(
    pool: &SqlitePool,
    deezer: Option<&deezer::Client>,
    user_id: i64,
    access: &Access,
    kind: &str,
    q: &str,
) -> Result<(&'static str, Vec<Candidate>), Refused> {
    let (mb, _) = mb_fake::start(0).await;
    let asker = Asker { user_id, access };
    search_music(pool, deezer, Some(&mb), &asker, kind, q, None)
        .await
        .unwrap()
}

type Row<'a> = (&'a str, Option<&'a str>, bool, bool);

fn rows(found: &[Candidate]) -> Vec<Row<'_>> {
    found
        .iter()
        .map(|c| {
            (
                c.title.as_str(),
                c.detail.as_deref(),
                c.in_library,
                c.wanted,
            )
        })
        .collect()
}

#[tokio::test]
async fn deezers_results_keep_their_order_and_are_marked_by_name() {
    let (pool, user) = rig().await;
    sqlx::query(
        "INSERT INTO requests (user_id, kind, title, artist, state, created_at)
         VALUES (?, 'song', 'Creep', 'Radiohead', 'requested', 0)",
    )
    .bind(user)
    .execute(&pool)
    .await
    .unwrap();
    let (deezer, _) = fake::start().await;
    let all = Access::default();
    let (source, songs) = look(&pool, Some(&deezer), user, &all, "song", "creep")
        .await
        .unwrap();
    assert_eq!(source, "Deezer");
    assert_eq!(
        rows(&songs),
        [
            ("Creep", Some("OK Computer, 6:23"), false, false),
            ("Paranoid Android", Some("OK Computer, 6:23"), false, true),
        ],
        "the same song listed again is left out"
    );
    assert_eq!(
        (songs[0].deezer_id, songs[0].requested, songs[0].closeness),
        (Some(fake::CREEP), Some(1), 100)
    );
    let (_, albums) = look(&pool, Some(&deezer), user, &all, "album", "ok computer")
        .await
        .unwrap();
    assert_eq!(
        rows(&albums),
        [
            ("OK Computer", Some("Album, 12 songs"), true, false),
            ("OK Computer OKNOTOK", Some("Album, 12 songs"), false, false),
        ]
    );
    assert_eq!(
        albums[0].poster.as_deref(),
        Some("/api/v1/music/albums/7/cover")
    );
    let (_, artists) = look(&pool, Some(&deezer), user, &all, "artist", "radiohead")
        .await
        .unwrap();
    assert_eq!(
        rows(&artists),
        [
            ("Radiohead", Some("4,123,456 fans on Deezer"), true, false),
            ("Radiohead", Some("1 fan on Deezer"), true, false),
        ]
    );
}

#[tokio::test]
async fn a_library_hidden_from_the_asker_isnt_told_of() {
    let (pool, user) = rig().await;
    sqlx::query(
        "INSERT INTO libraries (id, name, kind, path) VALUES (5, 'mine', 'music', '/mine')",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (deezer, _) = fake::start().await;
    let only_mine = Access::limited(Some(vec![5]), None);
    for kind in ["album", "artist", "song"] {
        let (_, found) = look(&pool, Some(&deezer), user, &only_mine, kind, "ok computer")
            .await
            .unwrap();
        assert!(found.iter().all(|c| !c.in_library && c.poster.is_none()));
    }
}

#[tokio::test]
async fn musicbrainz_answers_while_deezer_is_off_or_doesnt() {
    let (pool, user) = rig().await;
    let (deezer, log) = fake::start().await;
    let all = Access::default();
    for (client, q) in [
        (None, "creep"),
        (Some(&deezer), "broken"),
        (Some(&deezer), "quota"),
    ] {
        let (source, found) = look(&pool, client, user, &all, "song", q).await.unwrap();
        assert_eq!(source, "MusicBrainz");
        assert_eq!(
            (found[0].mb_recording_id.as_deref(), found[0].deezer_id),
            (Some(mb_fake::PARANOID_ANDROID), None)
        );
    }
    assert_eq!(
        fake::asked(&log),
        ["search track broken", "search track quota"]
    );
    // With neither to ask, it says which didn't answer.
    let asker = Asker {
        user_id: user,
        access: &all,
    };
    let refused = |client, q: &'static str| {
        let (pool, asker) = (&pool, &asker);
        async move {
            let found = search_music(pool, client, None, asker, "song", q, None).await;
            found.unwrap().unwrap_err()
        }
    };
    assert_eq!(
        refused(Some(&deezer), "broken").await,
        Refused::Outside("Deezer")
    );
    assert_eq!(refused(None, "creep").await, Refused::NoMusicBrainz);
}

#[tokio::test]
async fn refuses_what_it_cant_search_for_and_asks_nothing() {
    let (pool, user) = rig().await;
    let (deezer, log) = fake::start().await;
    let all = Access::default();
    for (kind, q, why) in [
        ("movie", "x", "kind is artist, album or song"),
        ("song", " ", "q is 1 to 200 characters"),
    ] {
        assert_eq!(
            look(&pool, Some(&deezer), user, &all, kind, q).await,
            Err(Refused::Invalid(why.into()))
        );
    }
    assert!(fake::asked(&log).is_empty());
}

#[test]
fn counts_read_as_people_write_them() {
    assert_eq!(counted(1, "fan", "fans"), "1 fan");
    assert_eq!(counted(999, "fan", "fans"), "999 fans");
    assert_eq!(counted(1_000, "fan", "fans"), "1,000 fans");
    assert_eq!(counted(12_345_678, "fan", "fans"), "12,345,678 fans");
    assert_eq!(length(187), "3:07");
}
