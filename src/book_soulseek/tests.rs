use super::*;
use crate::book_release::Wants;

/// A user's answer listing `files`, each `(path, size)`.
fn answer(user: &str, free: bool, files: &[(&str, i64)]) -> Response {
    let files: Vec<serde_json::Value> = files
        .iter()
        .map(|(path, size)| serde_json::json!({ "filename": path, "size": size }))
        .collect();
    serde_json::from_value(serde_json::json!({
        "username": user, "files": files, "hasFreeUploadSlot": free,
        "queueLength": 0, "uploadSpeed": 100,
    }))
    .unwrap()
}

fn dune(kind: &str) -> Wanted {
    Wanted {
        kind: kind.into(),
        title: "Dune".into(),
        author: Some("Frank Herbert".into()),
        language: Some("en".into()),
        colour: None,
        wants: Wants::All,
        have: Vec::new(),
        chapters: None,
        better: Default::default(),
    }
}

/// Each result's name, whether it's accepted, and its files.
fn summary(found: &Found) -> Vec<(String, bool, Vec<String>)> {
    found
        .results
        .iter()
        .map(|(c, name, d)| {
            let files = c.source.files.iter().map(|f| f.filename.clone()).collect();
            (name.clone(), d.accepted, files)
        })
        .collect()
}

#[test]
fn an_ebook_is_one_file_named_by_itself_or_with_its_folders() {
    let responses = [answer(
        "alice",
        true,
        &[
            ("@@books\\Frank Herbert\\Dune.epub", 900),
            ("@@books\\Frank Herbert\\Dune.mobi", 800),
            ("@@books\\Frank Herbert\\Children of Dune.epub", 700),
            ("@@books\\Frank Herbert\\.Dune.epub", 900),
            ("@@books\\Frank Herbert\\cover.jpg", 10),
        ],
    )];
    let found = found(Ok(responses.to_vec()), &dune("book"), &Rules::default());
    assert_eq!(
        found.outcome.results, 3,
        "hidden copies and pictures aren't books"
    );
    assert_eq!(
        summary(&found),
        [
            (
                "Frank Herbert - Dune.epub".to_owned(),
                true,
                vec!["@@books\\Frank Herbert\\Dune.epub".to_owned()]
            ),
            (
                "Frank Herbert - Dune.mobi".to_owned(),
                false,
                vec!["@@books\\Frank Herbert\\Dune.mobi".to_owned()]
            ),
            (
                "Frank Herbert - Children of Dune.epub".to_owned(),
                false,
                vec!["@@books\\Frank Herbert\\Children of Dune.epub".to_owned()]
            ),
        ]
    );
    let (candidate, _, mobi) = &found.results[1];
    assert_eq!(mobi.reasons, ["MOBI is never taken"]);
    assert_eq!(candidate.source.folder, "@@books\\Frank Herbert");
    assert_eq!(candidate.size(), 800);
}

#[test]
fn an_audiobook_is_a_folder_or_one_m4b() {
    let responses = [
        answer(
            "bob",
            false,
            &[
                ("Audio/Frank Herbert/Dune/CD1/01.mp3", 100),
                ("Audio/Frank Herbert/Dune/CD2/01.mp3", 100),
                ("Audio/Frank Herbert/Dune/cover.jpg", 5),
            ],
        ),
        answer(
            "carol",
            true,
            &[
                ("Frank Herbert/Dune.m4b", 300),
                ("Frank Herbert/Dune Messiah.m4b", 200),
            ],
        ),
    ];
    let found = found(
        Ok(responses.to_vec()),
        &dune("audiobook"),
        &Rules::default(),
    );
    assert_eq!(
        summary(&found),
        [
            // A free slot first: the folder of two M4Bs, then each of them.
            (
                "Frank Herbert M4B".to_owned(),
                false,
                vec![
                    "Frank Herbert/Dune.m4b".to_owned(),
                    "Frank Herbert/Dune Messiah.m4b".to_owned()
                ]
            ),
            (
                "Frank Herbert - Dune.m4b".to_owned(),
                true,
                vec!["Frank Herbert/Dune.m4b".to_owned()]
            ),
            (
                "Frank Herbert - Dune Messiah.m4b".to_owned(),
                false,
                vec!["Frank Herbert/Dune Messiah.m4b".to_owned()]
            ),
            // Disc folders fold into the book's; the cover isn't fetched.
            (
                "Frank Herbert - Dune MP3".to_owned(),
                true,
                vec![
                    "Audio/Frank Herbert/Dune/CD1/01.mp3".to_owned(),
                    "Audio/Frank Herbert/Dune/CD2/01.mp3".to_owned()
                ]
            ),
        ]
    );
    let rank = |n: usize| found.results[n].2.rank;
    assert!(rank(1) > rank(3), "M4B ranks over MP3");
}

#[test]
fn misfits_are_kept_only_a_few_and_a_failed_search_says_why() {
    let files: Vec<(String, i64)> = (0..40)
        .map(|n| (format!("Books/Other/Book {n}.epub"), 10))
        .collect();
    let listed: Vec<(&str, i64)> = files.iter().map(|(p, s)| (p.as_str(), *s)).collect();
    let found = found(
        Ok(vec![answer("dave", true, &listed)]),
        &dune("book"),
        &Rules::default(),
    );
    assert_eq!(found.outcome.results, 40);
    assert_eq!(found.results.len(), KEEP_MISFITS);

    let failed = super::found(
        Err(anyhow::anyhow!("slskd isn't answering")),
        &dune("book"),
        &Rules::default(),
    );
    assert_eq!(
        failed.outcome.error.as_deref(),
        Some("slskd isn't answering")
    );
    assert!(failed.results.is_empty());
}
