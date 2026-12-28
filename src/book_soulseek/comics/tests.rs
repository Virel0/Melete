use crate::book_release::{Rules, Wanted, Wants};
use crate::book_soulseek::found;
use crate::slskd::Response;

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

/// Berserk wanted whole, in English, with volume 2 in a library already.
fn berserk() -> Wanted {
    Wanted {
        kind: "comic".into(),
        title: "Berserk".into(),
        author: None,
        language: Some("en".into()),
        colour: None,
        wants: Wants::All,
        have: vec![2.0],
        chapters: None,
        better: Default::default(),
    }
}

#[test]
fn comic_files_are_results_and_a_folder_of_accepted_volumes_is_offered_whole() {
    let responses = [
        answer(
            "alice",
            true,
            &[
                ("@@m\\Berserk\\Berserk v01.cbz", 100),
                ("@@m\\Berserk\\Berserk v01.cbr", 90),
                ("@@m\\Berserk\\Berserk v02.cbz", 100),
                ("@@m\\Berserk\\Berserk v03-v05.cbz", 300),
                ("@@m\\Berserk\\Volume 06.cbr", 100),
                ("@@m\\Berserk\\Gantz v01.cbz", 100),
                ("@@m\\Berserk\\.Berserk v07.cbz", 100),
                ("@@m\\Berserk\\cover.jpg", 5),
            ],
        ),
        answer("bob", false, &[("Comics/Berserk/Berserk v08.cbz", 100)]),
    ];
    let found = found(Ok(responses.to_vec()), &berserk(), &Rules::default());
    assert_eq!(
        found.outcome.results, 8,
        "seven comic files and one folder; hidden files and pictures aren't comics"
    );
    let (folder, name, decision) = &found.results[0];
    assert_eq!(name, "Berserk (volumes 1, 6)");
    assert!(decision.accepted);
    assert_eq!(decision.volumes, ["1", "6"]);
    assert_eq!(folder.source.folder, "@@m\\Berserk");
    let files: Vec<&str> = folder
        .source
        .files
        .iter()
        .map(|f| f.filename.as_str())
        .collect();
    assert_eq!(
        files,
        [
            "@@m\\Berserk\\Berserk v01.cbz",
            "@@m\\Berserk\\Volume 06.cbr"
        ],
        "the best format of each single accepted volume; not the volume the library has, \
         the omnibus, another series or a hidden file"
    );
    assert_eq!(decision.format, None, "its volumes are in two formats");
    assert_eq!(decision.rank, Some(2), "ranked by its worst format (CBR)");

    let accepted: Vec<(&str, bool)> = found.results[1..]
        .iter()
        .map(|(_, name, d)| (name.as_str(), d.accepted))
        .collect();
    assert_eq!(
        accepted,
        [
            ("Berserk v01.cbz", true),
            ("Berserk v01.cbr", true),
            ("Berserk v02.cbz", false),
            ("Berserk v03-v05.cbz", true),
            ("Berserk - Volume 06.cbr", true),
            ("Gantz v01.cbz", false),
            // bob's one volume isn't a folder of several.
            ("Berserk v08.cbz", true),
        ]
    );
    let gantz = &found.results[6].2;
    assert_eq!(
        gantz.reasons[0],
        "it doesn't name the series (Berserk) on its own"
    );
}

#[test]
fn a_folder_with_one_accepted_volume_is_not_offered_whole() {
    let responses = [answer(
        "carol",
        true,
        &[
            ("Manga/Berserk/Berserk v01.cbz", 100),
            ("Manga/Berserk/Berserk v01.cbr", 100),
            ("Manga/Berserk/Berserk v02.cbz", 100),
        ],
    )];
    let found = found(Ok(responses.to_vec()), &berserk(), &Rules::default());
    assert_eq!(found.outcome.results, 3);
    assert!(
        found
            .results
            .iter()
            .all(|(c, _, _)| c.source.files.len() == 1)
    );
}
