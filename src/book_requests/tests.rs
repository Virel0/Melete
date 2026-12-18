use super::*;
use crate::db;

struct Rig {
    pool: SqlitePool,
    admin: User,
    alice: User,
}

async fn rig() -> Rig {
    let pool = db::open_in_memory().await;
    let admin = crate::auth::testing::user(&pool, "admin", true).await;
    let alice = crate::auth::testing::user(&pool, "alice", false).await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path, category) VALUES
             (1, 'books', 'books', '/b', NULL), (2, 'audio', 'audiobooks', '/a', NULL),
             (3, 'comics', 'comics', '/c', NULL), (4, 'manga', 'comics', '/m', 'manga');",
    )
    .execute(&pool)
    .await
    .unwrap();
    Rig { pool, admin, alice }
}

fn book(title: &str, author: &str) -> NewBookRequest {
    NewBookRequest {
        kind: "book".into(),
        title: title.into(),
        author: Some(author.into()),
        ..NewBookRequest::default()
    }
}

fn comic(title: &str) -> NewBookRequest {
    NewBookRequest {
        kind: "comic".into(),
        title: title.into(),
        ..NewBookRequest::default()
    }
}

/// An edition of `key`'s work in library `library`.
async fn on_disk(pool: &SqlitePool, library: i64, key: &str, number: Option<&str>) {
    let work: i64 = sqlx::query_scalar(
        "INSERT INTO book_works (key, title) VALUES (?, 'x')
         ON CONFLICT (key) DO UPDATE SET title = title RETURNING id",
    )
    .bind(key)
    .fetch_one(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO book_editions (library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title)
         VALUES (?, ?, 'epub', 1, 0, 1, 1, 1, ?, 'x')",
    )
    .bind(library)
    .bind(format!("{key}{}", number.unwrap_or_default()))
    .bind(work)
    .execute(pool)
    .await
    .unwrap();
}

#[test]
fn what_a_book_request_must_say() {
    let refused = |new: NewBookRequest| check(&new).unwrap_err();
    assert_eq!(
        refused(NewBookRequest {
            kind: "poem".into(),
            ..book("A", "B")
        }),
        "kind is book, audiobook or comic"
    );
    assert_eq!(
        refused(NewBookRequest {
            author: None,
            ..book("A", "B")
        }),
        "a book is asked for with its author"
    );
    assert_eq!(
        refused(book("  ", "B")),
        "title is 1 to 300 characters, with a letter or digit"
    );
    assert_eq!(
        refused(NewBookRequest {
            author: Some("A".into()),
            ..comic("X")
        }),
        "a comic is asked for by its series alone"
    );
    assert_eq!(
        refused(NewBookRequest {
            isbn: Some("123".into()),
            ..book("A", "B")
        }),
        "isbn isn't a valid ISBN"
    );
    assert_eq!(
        refused(NewBookRequest {
            language: Some("klingon".into()),
            ..book("A", "B")
        }),
        "language is a code such as en or pt-BR"
    );
    assert_eq!(
        refused(NewBookRequest {
            volumes: Some(vec!["1".into()]),
            ..book("A", "B")
        }),
        "volumes, from_volume, follow and manga are for a comic"
    );
    assert_eq!(
        refused(NewBookRequest {
            volumes: Some(vec!["1".into()]),
            from_volume: Some("2".into()),
            ..comic("X")
        }),
        "list volumes or give from_volume, not both"
    );
    assert_eq!(
        refused(NewBookRequest {
            volumes: Some(vec!["one".into()]),
            ..comic("X")
        }),
        "\"one\" isn't a volume number"
    );
    assert_eq!(
        refused(NewBookRequest {
            colour: Some("sepia".into()),
            manga: Some(true),
            ..comic("X")
        }),
        "colour is colour, black_and_white or either"
    );

    let asked = check(&NewBookRequest {
        isbn: Some("0-306-40615-2".into()),
        language: Some("fra".into()),
        ..book(" Piranesi ", "Susanna Clarke")
    })
    .unwrap();
    assert_eq!(
        (
            asked.title.as_str(),
            asked.isbn.as_deref(),
            asked.language.as_deref()
        ),
        ("Piranesi", Some("9780306406157"), Some("fr"))
    );
    let asked = check(&NewBookRequest {
        volumes: Some(vec!["03".into(), "1".into(), "3".into()]),
        ..comic("X")
    })
    .unwrap();
    let texts: Vec<&str> = asked
        .volumes
        .iter()
        .flatten()
        .map(|n| n.text.as_str())
        .collect();
    assert_eq!(
        (texts, asked.follow, asked.manga),
        (vec!["1", "3"], Some(false), Some(false))
    );
    assert_eq!(
        check(&comic("X")).unwrap().follow,
        Some(true),
        "all of it follows new volumes"
    );
}

#[tokio::test]
async fn what_the_requester_may_see_in_a_library_is_refused_and_the_rest_is_asked_for() {
    let r = rig().await;
    on_disk(&r.pool, 1, "name:susannaclarke\u{1f}piranesi", None).await;
    let access = Access::everything();
    let refused = create(
        &r.pool,
        &r.alice,
        &access,
        book("Piranesi", "Susanna Clarke"),
    )
    .await
    .unwrap()
    .unwrap_err();
    assert_eq!(
        refused,
        Refused::Conflict("the book is in the library already".into())
    );
    // Only in a library hidden from her: not there to her, so she may ask for it.
    let hidden = Access::limited(Some(vec![2]), None);
    let asked = create(
        &r.pool,
        &r.alice,
        &hidden,
        book("Piranesi", "Susanna Clarke"),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(asked.state, "requested");
    // Its audiobook isn't the book.
    let audio = NewBookRequest {
        kind: "audiobook".into(),
        ..book("Piranesi", "Susanna Clarke")
    };
    assert!(
        create(&r.pool, &r.alice, &access, audio)
            .await
            .unwrap()
            .is_ok()
    );
    // Asked again while it waits: the same request.
    assert_eq!(
        create(
            &r.pool,
            &r.alice,
            &hidden,
            book("piranesi", "susanna clarke")
        )
        .await
        .unwrap(),
        Err(Refused::Already(asked.id))
    );

    on_disk(&r.pool, 3, "series:frieren\u{1f}1", Some("1")).await;
    on_disk(&r.pool, 3, "series:frieren\u{1f}2", Some("2")).await;
    let some = |list: &[&str]| NewBookRequest {
        volumes: Some(list.iter().map(|v| (*v).into()).collect()),
        ..comic("Frieren")
    };
    assert_eq!(
        create(&r.pool, &r.alice, &access, some(&["2", "1"]))
            .await
            .unwrap(),
        Err(Refused::Conflict(
            "every volume asked for is in the library already".into()
        ))
    );
    assert!(
        create(&r.pool, &r.alice, &access, some(&["2", "3"]))
            .await
            .unwrap()
            .is_ok()
    );
}

#[tokio::test]
async fn a_series_asked_for_again_adds_to_what_is_wanted_and_drops_nothing() {
    let r = rig().await;
    let access = Access::everything();
    let manga = |new: NewBookRequest| NewBookRequest {
        manga: Some(true),
        ..new
    };
    let listed = manga(NewBookRequest {
        volumes: Some(vec!["5".into(), "2".into()]),
        ..comic("Berserk")
    });
    let mine = create(&r.pool, &r.admin, &access, listed)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (mine.state.as_str(), mine.service.as_str()),
        ("approved", "manga")
    );
    let wanted = || async {
        let row: (i64, String, Option<String>, bool) =
            sqlx::query_as("SELECT library_id, wants, from_volume, follow_new FROM wanted_comics")
                .fetch_one(&r.pool)
                .await
                .unwrap();
        let volumes: Vec<String> =
            sqlx::query_scalar("SELECT number FROM wanted_comic_volumes ORDER BY number_order")
                .fetch_all(&r.pool)
                .await
                .unwrap();
        (row, volumes)
    };
    assert_eq!(
        wanted().await,
        (
            (4, "listed".into(), None, false),
            vec!["2".into(), "5".into()]
        ),
        "the manga library"
    );

    // Alice's, from volume 7 on: wanted already, so approved at once and added.
    let from = manga(NewBookRequest {
        from_volume: Some("7".into()),
        ..comic("berserk")
    });
    let hers = create(&r.pool, &r.alice, &access, from)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((hers.state.as_str(), hers.decided_by), ("approved", None));
    assert_eq!(
        wanted().await,
        (
            (4, "from".into(), Some("7".into()), true),
            vec!["2".into(), "5".into()]
        )
    );
    // A later start doesn't narrow it; all of it widens it.
    let later = manga(NewBookRequest {
        from_volume: Some("9".into()),
        ..comic("Berserk")
    });
    let bob = crate::auth::testing::user(&r.pool, "bob", false).await;
    create(&r.pool, &bob, &access, later)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(wanted().await.0.2, Some("7".into()));
    let carol = crate::auth::testing::user(&r.pool, "carol", false).await;
    create(&r.pool, &carol, &access, manga(comic("Berserk")))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        wanted().await,
        ((4, "all".into(), None, true), vec!["2".into(), "5".into()])
    );
}

#[tokio::test]
async fn a_book_taken_off_the_wanted_list_can_be_asked_for_again() {
    let r = rig().await;
    let access = Access::everything();
    let mine = create(
        &r.pool,
        &r.admin,
        &access,
        book("Piranesi", "Susanna Clarke"),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(mine.state, "approved");
    assert!(mine.wanted_id.is_some());
    sqlx::query("DELETE FROM wanted_books")
        .execute(&r.pool)
        .await
        .unwrap();
    let again = create(
        &r.pool,
        &r.alice,
        &access,
        book("Piranesi", "Susanna Clarke"),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(again.state, "requested");
    let asked_again = create(
        &r.pool,
        &r.admin,
        &access,
        book("Piranesi", "Susanna Clarke"),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        (asked_again.id, asked_again.state.as_str()),
        (mine.id, "approved"),
        "reopened and approved"
    );
}

#[tokio::test]
async fn a_request_is_in_the_requesters_language_unless_it_says() {
    let r = rig().await;
    sqlx::query(
        "INSERT INTO user_languages (user_id, audio_languages, subtitle_languages, subtitle_mode,
             updated_at) VALUES (?, '[\"ja\"]', '[\"en\"]', 'always', 0)",
    )
    .bind(r.alice.id)
    .execute(&r.pool)
    .await
    .unwrap();
    let access = Access::everything();
    let read = create(&r.pool, &r.alice, &access, book("Kokoro", "Natsume Soseki"))
        .await
        .unwrap()
        .unwrap();
    let heard = NewBookRequest {
        kind: "audiobook".into(),
        ..book("Kokoro", "Natsume Soseki")
    };
    let heard = create(&r.pool, &r.alice, &access, heard)
        .await
        .unwrap()
        .unwrap();
    let said = NewBookRequest {
        language: Some("fr".into()),
        ..book("Sanshiro", "Natsume Soseki")
    };
    let said = create(&r.pool, &r.alice, &access, said)
        .await
        .unwrap()
        .unwrap();
    let language = |view: &RequestView| view.book.as_ref().unwrap().language.clone();
    assert_eq!(
        (language(&read), language(&heard), language(&said)),
        (Some("en".into()), Some("ja".into()), Some("fr".into()))
    );
    let none = create(&r.pool, &r.admin, &access, book("Mon", "Natsume Soseki"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(language(&none), None, "no languages of their own: any");
}

#[tokio::test]
async fn only_admins_choose_and_a_choice_that_cant_be_placed_keeps_nothing() {
    let r = rig().await;
    let access = Access::everything();
    let chosen = NewBookRequest {
        library_id: Some(1),
        ..book("A", "B")
    };
    assert_eq!(
        create(&r.pool, &r.alice, &access, chosen).await.unwrap(),
        Err(Refused::Invalid(
            "only an admin chooses where a request goes and how it's looked for".into()
        ))
    );
    let wrong = NewBookRequest {
        library_id: Some(2),
        ..book("A", "B")
    };
    assert_eq!(
        create(&r.pool, &r.admin, &access, wrong).await.unwrap(),
        Err(Refused::Invalid("library 2 isn't a books library".into()))
    );
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM requests")
        .fetch_one(&r.pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn a_mangas_colour_is_the_requesters_then_the_admins_then_either() {
    let r = rig().await;
    let access = Access::everything();
    let manga = |title: &str, colour: Option<&str>| NewBookRequest {
        manga: Some(true),
        colour: colour.map(str::to_owned),
        ..comic(title)
    };
    let colour = |view: RequestView| view.book.unwrap().colour;
    let ask = |new| create(&r.pool, &r.alice, &access, new);
    assert_eq!(
        colour(ask(manga("Berserk", None)).await.unwrap().unwrap()),
        Some("either".into())
    );
    sqlx::query("INSERT INTO book_request_defaults (kind, colour) VALUES ('manga', 'colour')")
        .execute(&r.pool)
        .await
        .unwrap();
    assert_eq!(
        colour(ask(manga("Monster", None)).await.unwrap().unwrap()),
        Some("colour".into())
    );
    sqlx::query("INSERT INTO user_reading (user_id, manga_colour) VALUES (?, 'black_and_white')")
        .bind(r.alice.id)
        .execute(&r.pool)
        .await
        .unwrap();
    assert_eq!(
        colour(ask(manga("Vagabond", None)).await.unwrap().unwrap()),
        Some("black_and_white".into())
    );
    assert_eq!(
        colour(ask(manga("Pluto", Some("either"))).await.unwrap().unwrap()),
        Some("either".into()),
        "asked for"
    );
    assert_eq!(
        ask(NewBookRequest {
            colour: Some("colour".into()),
            ..comic("Tintin")
        })
        .await
        .unwrap(),
        Err(Refused::Invalid("colour is for a manga".into()))
    );
    // A comic that isn't a manga goes where comics go, with no colour.
    let tintin = ask(comic("Tintin")).await.unwrap().unwrap();
    assert_eq!(tintin.service, "comics");
    assert_eq!(colour(tintin), None);
}

/// A work found on Open Library: what's kept of it, as `open_library::keep` keeps it.
async fn found(pool: &SqlitePool, id: &str, title: &str, author: &str, isbns: &[&str]) {
    let work = crate::open_library::Work {
        id: id.into(),
        title: title.into(),
        author: author.into(),
        year: None,
        isbns: isbns.iter().map(|i| (*i).into()).collect(),
    };
    crate::open_library::keep(pool, &[work], unix_now())
        .await
        .unwrap();
}

#[tokio::test]
async fn a_book_found_on_open_library_takes_its_title_author_and_isbns_from_there() {
    let r = rig().await;
    let access = Access::everything();
    let by_work = |id: &str| NewBookRequest {
        ol_work_id: Some(id.into()),
        ..book("whatever the client said", "someone else")
    };
    // Only a work a search found, only for a book or audiobook, only a work id.
    let refused = |r: Result<RequestView, Refused>| match r {
        Err(Refused::Invalid(why)) => why,
        other => panic!("{other:?}"),
    };
    let unknown = create(&r.pool, &r.alice, &access, by_work("OL1W")).await;
    assert!(refused(unknown.unwrap()).contains("no work a search found"));
    let not_a_work = create(&r.pool, &r.alice, &access, by_work("OL1M")).await;
    assert!(refused(not_a_work.unwrap()).contains("an Open Library work id"));
    let a_comic = NewBookRequest {
        ol_work_id: Some("OL1W".into()),
        ..comic("Frieren")
    };
    let a_comic = create(&r.pool, &r.alice, &access, a_comic).await;
    assert!(refused(a_comic.unwrap()).contains("for a book or audiobook"));

    found(
        &r.pool,
        "OL7W",
        "Piranesi",
        "Susanna Clarke",
        &["9781526622426"],
    )
    .await;
    // An edition with one of its ISBNs is in the library, whatever its file calls it.
    on_disk(
        &r.pool,
        1,
        "name:sclarke\u{1f}piranesi special edition",
        None,
    )
    .await;
    sqlx::query("UPDATE book_editions SET isbn = '9781526622426'")
        .execute(&r.pool)
        .await
        .unwrap();
    let there = create(&r.pool, &r.alice, &access, by_work("OL7W")).await;
    assert_eq!(
        there.unwrap(),
        Err(Refused::Conflict(
            "the book is in the library already".into()
        ))
    );
    sqlx::query("UPDATE book_editions SET isbn = NULL")
        .execute(&r.pool)
        .await
        .unwrap();

    let asked = create(&r.pool, &r.alice, &access, by_work("OL7W"))
        .await
        .unwrap()
        .unwrap();
    let book = asked.book.as_ref().unwrap();
    assert_eq!(
        (
            asked.title.as_str(),
            book.author.as_deref(),
            book.ol_work_id.as_deref()
        ),
        ("Piranesi", Some("Susanna Clarke"), Some("OL7W"))
    );
    // Approved, the wanted book keeps the work and its ISBNs, with the one asked for by.
    sqlx::query("UPDATE requests SET isbn = '9780000000002' WHERE id = ?")
        .bind(asked.id)
        .execute(&r.pool)
        .await
        .unwrap();
    approve_request(&r.pool, asked.id, Some(r.admin.id), &Choice::default())
        .await
        .unwrap()
        .unwrap();
    let wanted: (String, String) = sqlx::query_as("SELECT key, ol_work_id FROM wanted_books")
        .fetch_one(&r.pool)
        .await
        .unwrap();
    assert_eq!(
        wanted,
        (book_key("Susanna Clarke", "Piranesi"), "OL7W".into())
    );
    let isbns: Vec<String> = sqlx::query_scalar("SELECT isbn FROM wanted_book_isbns ORDER BY isbn")
        .fetch_all(&r.pool)
        .await
        .unwrap();
    assert_eq!(isbns, ["9780000000002", "9781526622426"]);
}

#[tokio::test]
async fn a_series_found_on_mangaupdates_is_asked_for_as_found_and_in_colour_as_its_coloured_edition()
 {
    let r = rig().await;
    let access = Access::everything();
    let by_series = |id: i64| NewBookRequest {
        mu_series_id: Some(id),
        ..comic("whatever the client said")
    };
    let unknown = create(&r.pool, &r.alice, &access, by_series(1))
        .await
        .unwrap();
    assert!(
        matches!(unknown, Err(Refused::Invalid(why)) if why.contains("no series a search found"))
    );
    let a_book = NewBookRequest {
        mu_series_id: Some(1),
        ..book("Berserk", "Kentaro Miura")
    };
    let a_book = create(&r.pool, &r.alice, &access, a_book).await.unwrap();
    assert!(matches!(a_book, Err(Refused::Invalid(why)) if why.contains("for a comic")));

    let found = |id, title: &str, kind: &str| crate::mangaupdates::Found {
        id,
        title: title.into(),
        kind: Some(kind.into()),
        year: None,
    };
    crate::mangaupdates::keep_found(
        &r.pool,
        &[
            found(1, "Berserk", "Manga"),
            found(3, "Short One", "Manhwa"),
            found(5, "Saga", "OEL"),
        ],
        unix_now(),
    )
    .await
    .unwrap();
    let details =
        |id, title: &str, complete, coloured: Option<(i64, &str)>| crate::mangaupdates::Details {
            id,
            title: title.into(),
            volumes: Some(2),
            complete,
            coloured: coloured.map(|(i, t)| (i, t.into())),
        };
    for d in [
        details(1, "Berserk", false, Some((2, "Berserk (Colored)"))),
        details(3, "Short One", true, None),
    ] {
        crate::mangaupdates::keep_details(&r.pool, &d, unix_now())
            .await
            .unwrap();
    }

    // In colour: the coloured edition; a manga by its kind; new volumes followed.
    sqlx::query("INSERT INTO user_reading (user_id, manga_colour) VALUES (?, 'colour')")
        .bind(r.alice.id)
        .execute(&r.pool)
        .await
        .unwrap();
    let asked = create(&r.pool, &r.alice, &access, by_series(1))
        .await
        .unwrap()
        .unwrap();
    let book = asked.book.as_ref().unwrap();
    assert_eq!(
        (
            asked.title.as_str(),
            book.mu_series_id,
            book.manga,
            book.colour.as_deref(),
            book.follow
        ),
        (
            "Berserk (Colored)",
            Some(2),
            Some(true),
            Some("colour"),
            Some(true)
        )
    );
    // In black and white: the series itself. A manhwa is a manga too; a complete series has no
    // new volumes to follow.
    let bw = NewBookRequest {
        colour: Some("black_and_white".into()),
        ..by_series(1)
    };
    let asked = create(&r.pool, &r.admin, &access, bw)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (asked.title.as_str(), asked.book.unwrap().mu_series_id),
        ("Berserk", Some(1))
    );
    let short = create(&r.pool, &r.admin, &access, by_series(3))
        .await
        .unwrap()
        .unwrap();
    let book = short.book.unwrap();
    assert_eq!(
        (book.manga, book.follow, book.colour.as_deref()),
        (Some(true), Some(false), Some("either"))
    );
    // Not a manga by its kind, so no colour; it says what it asks, and it's kept when approved.
    let saga = create(
        &r.pool,
        &r.admin,
        &access,
        NewBookRequest {
            library_id: Some(3),
            ..by_series(5)
        },
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        (saga.book.as_ref().unwrap().manga, saga.state.as_str()),
        (Some(false), "approved")
    );
    let kept: Option<i64> =
        sqlx::query_scalar("SELECT mu_series_id FROM wanted_comics WHERE key = 'saga'")
            .fetch_one(&r.pool)
            .await
            .unwrap();
    assert_eq!(kept, Some(5));
}

#[tokio::test]
async fn a_colour_for_a_series_mangaupdates_says_isnt_manga_is_refused() {
    let r = rig().await;
    let saga = crate::mangaupdates::Found {
        id: 5,
        title: "Saga".into(),
        kind: Some("OEL".into()),
        year: None,
    };
    crate::mangaupdates::keep_found(&r.pool, &[saga], unix_now())
        .await
        .unwrap();
    let asked = NewBookRequest {
        mu_series_id: Some(5),
        colour: Some("colour".into()),
        ..comic("Saga")
    };
    let refused = create(&r.pool, &r.alice, &Access::everything(), asked).await;
    assert_eq!(
        refused.unwrap().unwrap_err(),
        Refused::Invalid("colour is for a manga".into())
    );
}
