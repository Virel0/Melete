use super::fits::{Says, why_not};
use super::*;

fn files(paths: &[&str]) -> Vec<TorrentFile> {
    paths
        .iter()
        .map(|path| TorrentFile {
            path: (*path).to_owned(),
            size: 10,
        })
        .collect()
}

fn ranking(formats: &[&str]) -> Vec<String> {
    formats.iter().map(|f| (*f).to_owned()).collect()
}

fn names(picked: &[(&TorrentFile, String)]) -> Vec<(String, String)> {
    picked
        .iter()
        .map(|(f, n)| (f.path.clone(), n.clone()))
        .collect()
}

#[test]
fn an_ebook_is_one_file_of_the_best_format_named_for_the_book() {
    let release = files(&[
        "Dune/dune-v2.pdf",
        "Dune/Frank Herbert - Dune.epub",
        "Dune/Dune.mobi",
        "Dune/cover.jpg",
    ]);
    let picked = pick(&release, &ranking(&["EPUB", "PDF"]), "book", "Dune").unwrap();
    assert_eq!(
        names(&picked),
        [(
            "Dune/Frank Herbert - Dune.epub".to_owned(),
            "Dune.epub".to_owned()
        )]
    );
    let picked = pick(&release, &ranking(&["PDF", "EPUB"]), "book", "Dune").unwrap();
    assert_eq!(names(&picked)[0].1, "Dune.pdf");

    // MOBI is never a format taken, whatever else the release holds.
    let mobi = files(&["Dune/Dune.mobi", "Dune/Dune.azw3"]);
    let Err(Stop::Fail(why)) = pick(&mobi, &ranking(&["EPUB", "PDF"]), "book", "Dune") else {
        panic!("a release of MOBI and AZW3 only was taken");
    };
    assert_eq!(why, "it holds no book file in a format taken (EPUB, PDF)");

    // Two EPUBs: which is the book can't be told, so neither is taken.
    let two = files(&["Dune/Dune.epub", "Dune/Dune Messiah.epub"]);
    assert!(matches!(
        pick(&two, &ranking(&["EPUB", "PDF"]), "book", "Dune"),
        Err(Stop::Fail(why)) if why.contains("2 EPUB files")
    ));
}

#[test]
fn an_audiobook_is_every_file_of_the_best_format_by_its_own_name() {
    let release = files(&[
        "Dune/CD1/Dune 01.mp3",
        "Dune/CD1/Dune 02.mp3",
        "Dune/Dune.m4b",
        "Dune/cover.jpg",
    ]);
    let picked = pick(&release, &ranking(&["MP3", "M4B"]), "audiobook", "Dune").unwrap();
    assert_eq!(
        names(&picked),
        [
            ("Dune/CD1/Dune 01.mp3".to_owned(), "Dune 01.mp3".to_owned()),
            ("Dune/CD1/Dune 02.mp3".to_owned(), "Dune 02.mp3".to_owned()),
        ]
    );
    let picked = pick(&release, &ranking(&["M4B", "MP3"]), "audiobook", "Dune").unwrap();
    assert_eq!(
        names(&picked),
        [("Dune/Dune.m4b".to_owned(), "Dune.m4b".to_owned())]
    );

    // Two files of one name in different folders would overwrite each other.
    let clash = files(&["Dune/CD1/01.mp3", "Dune/CD2/01.mp3"]);
    assert!(matches!(
        pick(&clash, &ranking(&["MP3"]), "audiobook", "Dune"),
        Err(Stop::Fail(why)) if why == "two of its files are named 01.mp3"
    ));
}

#[test]
fn a_path_leaving_the_torrents_folder_is_refused() {
    for odd in [
        "/etc/Dune.epub",
        "Dune/../Dune.epub",
        "Dune//Dune.epub",
        "./Dune.epub",
    ] {
        let release = files(&[odd]);
        assert!(
            matches!(
                pick(&release, &ranking(&["EPUB"]), "book", "Dune"),
                Err(Stop::Fail(why)) if why.starts_with("Deluge lists a file with an odd path")
            ),
            "{odd}"
        );
    }
}

fn dune() -> WantedBook {
    WantedBook {
        kind: "book".into(),
        title: "Dune".into(),
        author: "Frank Herbert".into(),
        language: Some("en".into()),
        isbns: vec!["9780441172719".into()],
        library: None,
    }
}

fn says(title: Option<&str>, authors: &[&str]) -> Says {
    Says {
        title: title.map(str::to_owned),
        authors: authors.iter().map(|a| (*a).to_owned()).collect(),
        ..Says::default()
    }
}

#[test]
fn a_book_fits_by_its_title_and_author_or_by_its_isbn() {
    let wanted = dune();
    for fits in [
        says(Some("Dune"), &["Frank Herbert"]),
        says(Some("DUNE: Deluxe Edition"), &["Herbert, Frank"]),
        says(
            Some("Dune - 40th anniversary"),
            &["Frank Herbert", "Brian Herbert"],
        ),
        says(Some("Dune"), &["Frank P. Herbert"]),
        Says {
            isbn: Some("978-0-441-17271-9".into()),
            ..says(Some("Something else"), &[])
        },
        Says {
            language: Some("en-GB".into()),
            ..says(Some("Dune"), &["Frank Herbert"])
        },
    ] {
        assert_eq!(why_not(&wanted, &fits), None, "{fits:?}");
    }
}

#[test]
fn a_book_saying_its_another_or_nothing_doesnt_fit() {
    let wanted = dune();
    assert_eq!(
        why_not(&wanted, &says(Some("Children of Dune"), &["Frank Herbert"])).as_deref(),
        Some("it says it's \"Children of Dune\" by Frank Herbert")
    );
    assert_eq!(
        why_not(&wanted, &says(Some("Dune"), &["Brian Herbert"])).as_deref(),
        Some("it says it's \"Dune\" by Brian Herbert")
    );
    assert_eq!(
        why_not(&wanted, &says(Some("Dune"), &[])).as_deref(),
        Some("it says it's \"Dune\" by no one")
    );
    assert_eq!(
        why_not(&wanted, &says(Some("  "), &[])).as_deref(),
        Some("it says nothing about itself: no title, no author")
    );
    let french = Says {
        language: Some("fr".into()),
        ..says(Some("Dune"), &["Frank Herbert"])
    };
    assert_eq!(
        why_not(&wanted, &french).as_deref(),
        Some("it says it's in another language (fr)")
    );
    // An ISBN that isn't the book's proves nothing either way.
    let other_isbn = Says {
        isbn: Some("9780441013593".into()),
        ..says(Some("Dune Messiah"), &["Frank Herbert"])
    };
    assert!(why_not(&wanted, &other_isbn).is_some());
}

#[test]
fn a_volume_is_the_same_however_its_written() {
    let wanted = WantedBook {
        kind: "book".into(),
        title: "Salt Kingdom, Vol. 5 (light novel)".into(),
        author: "Rin Asakura".into(),
        language: Some("en".into()),
        isbns: Vec::new(),
        library: None,
    };
    let says = |title: &str| Says {
        title: Some(title.into()),
        authors: vec!["Rin Asakura".into()],
        ..Says::default()
    };
    for fits in [
        "Salt Kingdom: Volume 5",
        "Salt Kingdom, Vol. 05 (Light Novel)",
    ] {
        assert_eq!(why_not(&wanted, &says(fits)), None, "{fits}");
    }
    assert!(why_not(&wanted, &says("Salt Kingdom: Volume 6")).is_some());
    assert!(why_not(&wanted, &says("Salt Kingdom")).is_some());
}
