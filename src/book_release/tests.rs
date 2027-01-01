use super::*;

fn book(kind: &str, title: &str, author: &str) -> Wanted {
    Wanted {
        kind: kind.to_owned(),
        title: title.to_owned(),
        author: Some(author.to_owned()),
        language: Some("en".to_owned()),
        colour: None,
        wants: Wants::All,
        have: Vec::new(),
        chapters: None,
        better: Default::default(),
    }
}

fn comic(title: &str, wants: Wants, have: &[f64], colour: Option<&str>) -> Wanted {
    Wanted {
        kind: "comic".to_owned(),
        title: title.to_owned(),
        author: None,
        language: None,
        colour: colour.map(str::to_owned),
        wants,
        have: have.to_vec(),
        chapters: None,
        better: Default::default(),
    }
}

fn volumes(release: &BookRelease) -> Option<(String, String)> {
    release
        .volumes
        .as_ref()
        .map(|(a, b)| (a.text.clone(), b.text.clone()))
}

#[test]
fn release_names_say_their_format_language_volumes_and_colour() {
    let dune = parse("Frank Herbert - Dune (1965) [EPUB] English");
    assert_eq!((dune.format, dune.language), (Some("EPUB"), Some("en")));
    assert!(!dune.chapters && !dune.abridged && !dune.coloured);
    assert_eq!(
        parse("Dune.Frank.Herbert.epub.pdf").format,
        None,
        "two formats"
    );
    assert_eq!(parse("Dune - Frank Herbert").format, None);
    assert_eq!(parse("Dune Frank Herbert AZW3").format, Some("AZW3"));
    assert_eq!(parse("Dune Frank Herbert kfx").format, Some("AZW3"));
    assert_eq!(parse("Dune Frank Herbert MOBI").format, Some("MOBI"));
    assert_eq!(parse("Dune VF epub").language, Some("fr"));
    assert_eq!(parse("Dune English French epub").language, None);
    assert!(parse("Dune (Abridged) MP3").abridged);
    assert!(!parse("Dune (Unabridged) M4B").abridged);
    for (name, first, last) in [
        (
            "Berserk v01-v41 (2003-2022) (Digital) (Group).cbz",
            "1",
            "41",
        ),
        ("Berserk Vol. 3 (Digital).cbz", "3", "3"),
        ("Berserk Volumes 1 to 3 CBR", "1", "3"),
        ("Berserk v10.5 cbz", "10.5", "10.5"),
        ("Asterix Tome 2 cbz", "2", "2"),
        ("Berserk v12-v4 cbz", "12", "12"),
    ] {
        let read = parse(name);
        assert_eq!(volumes(&read), Some((first.into(), last.into())), "{name}");
        assert!(!read.chapters, "{name}");
    }
    for name in [
        "Berserk c001-010 (Digital)",
        "Berserk Chapter 5",
        "Berserk Ch 12",
    ] {
        let read = parse(name);
        assert!(read.chapters && read.volumes.is_none(), "{name}");
    }
    assert!(parse("Berserk (Colored) v01 cbz").coloured);
    assert!(parse("One Piece - Digital Colored Comics v05").coloured);
    assert!(parse("Dragon Ball Full Color v01").coloured);
    assert!(parse("JoJo Official Colored v01").coloured);
    assert!(parse("ワンピース カラー版 v01").coloured);
    assert!(!parse("Berserk v01 cbz").coloured);
}

#[test]
fn mobi_and_azw3_are_never_taken_and_an_ebook_must_say_its_format() {
    let rules = Rules::default();
    let dune = book("book", "Dune", "Frank Herbert");
    assert!(decide("Frank Herbert - Dune (1965) EPUB", &dune, &rules).accepted);
    for (name, why) in [
        ("Frank Herbert - Dune MOBI", "MOBI is never taken"),
        ("Frank Herbert - Dune AZW3", "AZW3 is never taken"),
        ("Frank Herbert - Dune", "it doesn't say its format"),
        (
            "Frank Herbert - Dune CBZ",
            "CBZ isn't a format taken for this",
        ),
    ] {
        let decision = decide(name, &dune, &rules);
        assert!(!decision.accepted, "{name}");
        assert_eq!(decision.reasons, [why], "{name}");
    }
    let pdf = decide("Frank Herbert - Dune PDF", &dune, &rules);
    let epub = decide("Frank Herbert - Dune EPUB", &dune, &rules);
    assert!(epub.rank > pdf.rank && pdf.accepted);
    // An audiobook or a comic that says no format is taken, below one that says it.
    let audiobook = book("audiobook", "Dune", "Frank Herbert");
    let unsaid = decide("Frank Herbert - Dune (Unabridged)", &audiobook, &rules);
    let m4b = decide("Frank Herbert - Dune (Unabridged) M4B", &audiobook, &rules);
    assert!(unsaid.accepted && m4b.accepted);
    assert_eq!((unsaid.rank, m4b.rank), (Some(0), Some(2)));
    let berserk = comic("Berserk", Wants::All, &[], None);
    assert!(decide("Berserk v01 (Digital)", &berserk, &rules).accepted);
    assert!(!decide("Berserk v01 AZW3", &berserk, &rules).accepted);
}

#[test]
fn a_book_is_taken_only_by_its_author_and_its_own_title() {
    let rules = Rules::default();
    let dune = book("book", "Dune", "Frank Herbert");
    for name in [
        "Frank Herbert - Dune EPUB",
        "Dune by Frank Herbert (Retail) EPUB",
        "Dune - Frank Herbert - 1965 epub",
        "Herbert, Frank - Dune Deluxe Edition epub",
    ] {
        assert!(decide(name, &dune, &rules).accepted, "{name}");
    }
    for (name, why) in [
        (
            "Frank Herbert - Dune Messiah EPUB",
            "it doesn't name the book (Dune) on its own",
        ),
        (
            "Brian Herbert - Dune EPUB",
            "it doesn't name the author (Frank Herbert)",
        ),
    ] {
        assert_eq!(decide(name, &dune, &rules).reasons, [why], "{name}");
    }
    let unknown = Wanted {
        author: None,
        ..dune.clone()
    };
    assert!(!decide("Frank Herbert - Dune EPUB", &unknown, &rules).accepted);
}

#[test]
fn a_title_inside_another_books_title_isnt_the_book() {
    let rules = Rules::default();
    let dune = book("book", "Dune", "Frank Herbert");
    for name in [
        "Frank Herbert - Children of Dune EPUB",
        "Frank Herbert - The Road to Dune EPUB",
        "Frank Herbert - Heretics of Dune epub",
    ] {
        assert_eq!(
            decide(name, &dune, &rules).reasons,
            ["it doesn't name the book (Dune) on its own"],
            "{name}"
        );
    }
    for name in [
        "Frank Herbert - Dune Chronicles 01 - Dune EPUB",
        "[ebook] Dune - Frank Herbert epub",
        "Herbert Frank Dune epub",
    ] {
        assert!(decide(name, &dune, &rules).accepted, "{name}");
    }
    let children = book("book", "Children of Dune", "Frank Herbert");
    assert!(decide("Frank Herbert - Children of Dune EPUB", &children, &rules).accepted);
}

#[test]
fn a_comic_is_taken_for_wanted_volumes_the_library_lacks_and_never_as_chapters() {
    let rules = Rules::default();
    let all = comic("Berserk", Wants::All, &[1.0, 2.0], None);
    let pack = decide("Berserk v01-v04 (Digital) cbz", &all, &rules);
    assert!(pack.accepted);
    assert_eq!(pack.volumes, ["3", "4"]);
    for (name, why) in [
        (
            "Berserk v01-v02 cbz",
            "it has no volume that's wanted and not in the library",
        ),
        (
            "Berserk c001-010 cbz",
            "it's chapters, and only volumes are taken",
        ),
        ("Berserk (Digital) cbz", "it doesn't say which volume"),
        (
            "Berserk of Gluttony v05 cbz",
            "it doesn't name the series (Berserk) on its own",
        ),
    ] {
        assert_eq!(decide(name, &all, &rules).reasons, [why], "{name}");
    }
    let from = comic("Berserk", Wants::From(10.0, vec![2.0]), &[], None);
    let some = decide("Berserk v01-v11 cbz", &from, &rules);
    assert_eq!(some.volumes, ["2", "10", "11"]);
    let listed = comic("Berserk", Wants::Listed(vec![3.0, 10.5]), &[], None);
    assert_eq!(
        decide("Berserk v10.5 cbz", &listed, &rules).volumes,
        ["10.5"]
    );
    assert!(!decide("Berserk v04 cbz", &listed, &rules).accepted);
}

#[test]
fn a_manga_in_colour_takes_coloured_releases_and_black_and_white_only_when_allowed() {
    let mut rules = Rules::default();
    let wanted = comic("Berserk (Colored)", Wants::All, &[], Some("colour"));
    let coloured = decide("Berserk (Colored) v01 cbz", &wanted, &rules);
    assert!(coloured.accepted && coloured.coloured && !coloured.fallback);
    // A coloured edition's releases word it their own way.
    assert!(decide("Berserk - Full Color v01 cbz", &wanted, &rules).accepted);
    let plain = decide("Berserk v01 cbz", &wanted, &rules);
    assert_eq!(
        plain.reasons,
        ["it isn't coloured, and the manga is wanted in colour"]
    );
    rules.colour_fallback = true;
    let plain = decide("Berserk v01 cbz", &wanted, &rules);
    assert!(plain.accepted && plain.fallback);
}

#[test]
fn a_manga_in_black_and_white_never_takes_a_coloured_one_and_either_takes_both() {
    let rules = Rules {
        colour_fallback: true,
        ..Rules::default()
    };
    let wanted = comic("Berserk", Wants::All, &[], Some("black_and_white"));
    assert!(decide("Berserk v01 cbz", &wanted, &rules).accepted);
    assert_eq!(
        decide("Berserk (Colored) v01 cbz", &wanted, &rules).reasons,
        ["it's coloured, and the manga is wanted in black and white"]
    );
    let either = comic("Berserk", Wants::All, &[], Some("either"));
    for name in ["Berserk v01 cbz", "Berserk Official Colored v01 cbz"] {
        let decision = decide(name, &either, &rules);
        assert!(decision.accepted && !decision.fallback, "{name}");
    }
}

#[test]
fn a_release_in_another_language_or_abridged_is_refused() {
    let rules = Rules::default();
    let mut dune = book("audiobook", "Dune", "Frank Herbert");
    assert_eq!(
        decide("Frank Herbert - Dune German M4B", &dune, &rules).reasons,
        ["it's in another language (de)"]
    );
    assert_eq!(
        decide("Frank Herbert - Dune Abridged M4B", &dune, &rules).reasons,
        ["it's abridged"]
    );
    dune.language = Some("de-AT".to_owned());
    assert!(decide("Frank Herbert - Dune Deutsch M4B", &dune, &rules).accepted);
    assert_eq!(
        decide("Frank Herbert - Dune M4B", &dune, &rules).reasons,
        ["it doesn't say it's in the language wanted (de-AT)"]
    );
    dune.language = None;
    assert!(decide("Frank Herbert - Dune Japanese M4B", &dune, &rules).accepted);
}

#[tokio::test]
async fn rules_hold_their_defaults_until_saved_and_a_bad_ranking_is_refused() {
    let pool = crate::db::open_in_memory().await;
    assert_eq!(rules(&pool).await.unwrap(), Rules::default());
    let mine = Rules {
        books: vec!["PDF".into(), "EPUB".into()],
        colour_fallback: true,
        ..Rules::default()
    };
    save(&pool, &mine, 5).await.unwrap();
    assert_eq!(rules(&pool).await.unwrap(), mine);
    for (books, problem) in [
        (vec!["EPUB", "MOBI"], "books ranks only EPUB, PDF"),
        (vec!["AZW3"], "books ranks only EPUB, PDF"),
        (vec!["EPUB", "EPUB"], "books ranks EPUB twice"),
        (vec![], "books ranks one format at least"),
    ] {
        let bad = Rules {
            books: books.into_iter().map(str::to_owned).collect(),
            ..Rules::default()
        };
        assert_eq!(bad.problem().as_deref(), Some(problem));
        assert!(save(&pool, &bad, 6).await.is_err());
    }
    assert_eq!(rules(&pool).await.unwrap(), mine, "nothing bad was kept");
}

#[tokio::test]
async fn a_wanted_comic_is_read_with_the_volumes_its_library_has() {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (3, 'comics', 'comics', '/c');
         INSERT INTO book_series (id, key, name) VALUES (1, 'berserk', 'Berserk');
         INSERT INTO book_works (id, key, title, series_id, series_number, series_order) VALUES
             (1, 'series:berserk' || char(31) || '2', 'Berserk 2', 1, '2', 2);
         INSERT INTO book_editions (library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title) VALUES
             (3, 'Berserk/2.cbz', 'cbz', 1, 0, 1, 1, 1, 1, 'Berserk 2');
         INSERT INTO wanted_comics (id, title, key, manga, colour, language, library_id,
             monitored, wants, from_volume, from_order, follow_new, added_at) VALUES
             (7, 'Berserk', 'berserk', 1, 'colour', 'en', 3, 1, 'from', '10', 10, 1, 0);
         INSERT INTO wanted_comic_volumes (comic_id, number, number_order) VALUES (7, '3', 3);
         INSERT INTO wanted_books (id, kind, title, author, key, language, monitored, added_at)
             VALUES (4, 'audiobook', 'Dune', 'Frank Herbert', 'name:x', NULL, 1, 0);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let berserk = wanted_comic(&pool, 7).await.unwrap().unwrap();
    assert_eq!(berserk.wants, Wants::From(10.0, vec![3.0]));
    assert_eq!(berserk.have, [2.0]);
    assert_eq!(
        (berserk.colour.as_deref(), berserk.language.as_deref()),
        (Some("colour"), Some("en"))
    );
    let dune = wanted_book(&pool, 4).await.unwrap().unwrap();
    assert_eq!(
        (dune.kind.as_str(), dune.author.as_deref()),
        ("audiobook", Some("Frank Herbert"))
    );
    assert!(wanted_comic(&pool, 8).await.unwrap().is_none());
    assert!(wanted_book(&pool, 7).await.unwrap().is_none());
}

#[tokio::test]
async fn a_chapter_in_the_library_isnt_the_volume_of_its_number() {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (3, 'comics', 'comics', '/c');
         INSERT INTO book_series (id, key, name) VALUES (1, 'berserk', 'Berserk');
         INSERT INTO book_works (id, key, title, series_id, series_number, series_order) VALUES
             (1, 'series:berserk' || char(31) || 'c2', 'Berserk c2', 1, 'c2', 2),
             (2, 'series:berserk' || char(31) || '3', 'Berserk 3', 1, '3', 3);
         INSERT INTO book_editions (library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title) VALUES
             (3, 'Berserk/c2.cbz', 'cbz', 1, 0, 1, 1, 1, 1, 'Berserk c2'),
             (3, 'Berserk/3.cbz', 'cbz', 1, 0, 1, 1, 1, 2, 'Berserk 3');
         INSERT INTO wanted_comics (id, title, key, manga, colour, language, library_id,
             monitored, wants, from_volume, from_order, follow_new, added_at) VALUES
             (7, 'Berserk', 'berserk', 1, 'colour', 'en', 3, 1, 'all', NULL, NULL, 1, 0);",
    )
    .execute(&pool)
    .await
    .unwrap();
    let berserk = wanted_comic(&pool, 7).await.unwrap().unwrap();
    assert_eq!(berserk.have, [3.0]);
}

#[test]
fn a_chapter_that_says_its_volume_isnt_the_volume() {
    for name in [
        "Berserk Vol.03 Ch.012 (Digital)",
        "Berserk v03 - Chapter 12",
    ] {
        let read = parse(name);
        assert!(read.chapters && read.volumes.is_none(), "{name}");
    }
    let read = parse("Berserk v03 (c012-020) (Digital)");
    assert!(!read.chapters && read.volumes.is_some());
}

#[test]
fn a_light_novel_is_taken_by_title_and_volume_and_other_books_still_need_their_author() {
    let rules = Rules::default();
    let wanted = book("book", "Salt Kingdom, Vol. 5 (light novel)", "Rin Asakura");
    let name = "[Group] Salt Kingdom Volume 05 (Light Novel) [EPUB]";
    assert!(decide(name, &wanted, &rules).accepted);
    assert!(names(name, &wanted), "an RSS release too");
    for refused in [
        "[Group] Salt Kingdom Vol. 6 (Light Novel) [EPUB]",
        "[Group] Salt Kingdom Vol. 5 [EPUB]",
        "[Group] Salt Kingdom Vol. 5 (Light Novel) [MOBI]",
        "[Group] Salt Kingdom Vol. 5 (Light Novel)",
    ] {
        assert!(!decide(refused, &wanted, &rules).accepted, "{refused}");
    }
    // An audiobook isn't read as one.
    let heard = book(
        "audiobook",
        "Salt Kingdom, Vol. 5 (light novel)",
        "Rin Asakura",
    );
    assert!(!decide("Salt Kingdom Vol. 5 (Light Novel) [M4B]", &heard, &rules).accepted);
}
