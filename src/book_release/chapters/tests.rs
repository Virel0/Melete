use super::super::*;
use super::*;

fn berserk(chapters: Option<Chapters>) -> Wanted {
    Wanted {
        kind: "comic".into(),
        title: "Berserk".into(),
        author: None,
        language: Some("en".into()),
        colour: None,
        wants: Wants::All,
        have: vec![1.0, 2.0],
        chapters,
        better: Default::default(),
    }
}

/// From chapter 20 on, with chapter 22 here and a volume holding 18 to 21.
fn from_20() -> Chapters {
    Chapters {
        from: 20.0,
        have: vec![22.0],
        collected: vec![(18.0, 21.0)],
        seen: None,
    }
}

#[test]
fn chapters_are_taken_only_for_a_series_they_are_wanted_of() {
    let rules = Rules::default();
    let decide = |name: &str, wanted: &Wanted| {
        let decision = decide(name, wanted, &rules);
        (decision.volumes, decision.reasons)
    };
    let on = berserk(Some(from_20()));
    let took = |name: &str| decide(name, &on);
    assert_eq!(took("Berserk c023 (Digital) cbz").0, ["c23"]);
    assert_eq!(took("Berserk - Chapter 23.5 cbz").0, ["c23.5"]);
    assert_eq!(took("Berserk Vol.3 Ch.024 cbz").0, ["c24"]);
    assert_eq!(took("Berserk c019-c024 cbz").0, ["c23", "c24"]);
    // Here, in a volume here, before the one asked for, or not saying which.
    for name in [
        "Berserk c022 cbz",
        "Berserk c021 cbz",
        "Berserk c005 cbz",
        "Berserk c001-c019 cbz",
    ] {
        let (volumes, reasons) = took(name);
        assert!(volumes.is_empty(), "{name}");
        assert_eq!(
            reasons,
            ["it has no chapter that's wanted and not in the library"],
            "{name}"
        );
    }
    assert_eq!(
        took("Berserk chapters cbz").1,
        ["it doesn't say which chapter"]
    );
    // Another series, and a volume, are decided as before.
    assert!(!took("Berserk of Gluttony c023 cbz").1.is_empty());
    assert_eq!(took("Berserk v03 cbz").0, ["3"]);
    assert_eq!(
        decide("Berserk c023 cbz", &berserk(None)).1,
        ["it's chapters, and only volumes are taken"]
    );
}

#[test]
fn chapters_are_missing_until_every_one_out_is_here_or_in_a_volume() {
    let chapters = |seen| Chapters { seen, ..from_20() };
    assert!(
        chapters(None).missing(),
        "none seen yet, so it's looked for"
    );
    assert!(!chapters(Some(22)).missing());
    assert!(chapters(Some(23)).missing());
}

#[test]
fn the_last_chapter_out_is_learnt_from_names_that_are_the_series_exactly() {
    let wanted = berserk(None);
    let seen = |names: &[&str]| last_chapter_seen(names.iter().copied(), &wanted);
    assert_eq!(
        seen(&["Berserk c370", "Berserk Vol.42 Ch.372.5", "Berserk v43"]),
        Some(372)
    );
    assert_eq!(
        seen(&["Berserk of Gluttony c400", "Berserk c400 French"]),
        None
    );
    assert_eq!(last_volume_seen(["Berserk c370"], &wanted), None);
}

#[test]
fn a_page_says_its_chapter_by_its_name_or_its_folder() {
    for (name, chapter) in [
        ("Berserk v02 c009 - p004 [Group].jpg", Some(9.0)),
        ("Berserk - c010.5 (v02) - p004.jpg", Some(10.5)),
        ("Berserk v02/Chapter 11/004.jpg", Some(11.0)),
        // A bare number may be a part or a volume.
        ("12/004.jpg", None),
        ("Berserk v02 - p004.jpg", None),
        ("Berserk v02 c009-011 - p004.jpg", None),
    ] {
        assert_eq!(chapter_of_page(name), chapter, "{name}");
    }
}
