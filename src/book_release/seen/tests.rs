use super::*;
use crate::book_release::Wants;

fn comic(title: &str, language: Option<&str>) -> Wanted {
    Wanted {
        kind: "comic".into(),
        title: title.into(),
        author: None,
        language: language.map(str::to_owned),
        colour: None,
        wants: Wants::All,
        have: Vec::new(),
        chapters: None,
        better: Default::default(),
    }
}

#[test]
fn a_name_counts_only_when_its_series_is_exactly_the_one_wanted() {
    let berserk = comic("Berserk", Some("en"));
    let seen = |name: &str| series_volume(name, &berserk);
    assert_eq!(seen("Berserk v42 (2024) (Digital) cbz"), Some(42));
    assert_eq!(seen("Berserk - Vol. 7"), Some(7));
    assert_eq!(seen("Berserk v01-v12"), Some(12), "a pack counts its last");
    assert_eq!(
        seen("Berserk v10.5"),
        Some(10),
        "a part volume counts as the whole before it"
    );
    assert_eq!(seen("Berserk Deluxe Edition v03"), None, "another edition");
    assert_eq!(
        seen("[Group] Berserk v42"),
        None,
        "anything before the series"
    );
    assert_eq!(seen("Berserk Chapter 300"), None, "chapters");
    assert_eq!(seen("Berserk"), None, "no volume");
    assert_eq!(
        seen("Berserk v12 French"),
        None,
        "another language's numbering"
    );
    assert_eq!(
        series_volume("Berserk v12 French", &comic("Berserk", None)),
        Some(12)
    );
    // Colour words are left out on both sides.
    let coloured = comic("Berserk (Colored)", Some("en"));
    assert_eq!(series_volume("Berserk (Coloured) v03", &coloured), Some(3));
    assert_eq!(series_volume("Berserk v03", &coloured), Some(3));
    assert_eq!(
        last_volume_seen(
            ["Berserk v04", "Berserk v09", "Berserk Deluxe v30"],
            &berserk
        ),
        Some(9)
    );
}
