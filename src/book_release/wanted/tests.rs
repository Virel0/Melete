use super::*;

fn comic(wants: Wants, have: &[f64]) -> Wanted {
    Wanted {
        kind: "comic".into(),
        title: "Frieren".into(),
        author: None,
        language: None,
        colour: None,
        wants,
        have: have.to_vec(),
        chapters: None,
        better: Default::default(),
    }
}

#[test]
fn a_comic_that_doesnt_follow_wants_only_the_volumes_its_series_had() {
    // All of it, with 12 volumes known when it was asked for: 1 to 12, never a 13th.
    assert_eq!(
        volumes_wanted(Some(0.0), Vec::new(), false, Some(12), Some(14)),
        Wants::Listed((1..=12).map(f64::from).collect())
    );
    // From 10.5 on: that one and 11 to 12.
    assert_eq!(
        volumes_wanted(Some(10.5), Vec::new(), false, Some(12), Some(14)),
        Wants::Listed(vec![10.5, 11.0, 12.0])
    );
    // Nothing known: every volume, as before.
    assert_eq!(
        volumes_wanted(Some(0.0), Vec::new(), false, None, None),
        Wants::All
    );
}

#[test]
fn a_comic_that_follows_wants_new_volumes_as_they_are_listed() {
    assert_eq!(
        volumes_wanted(Some(0.0), Vec::new(), true, Some(12), Some(14)),
        Wants::All
    );
    assert_eq!(
        volumes_wanted(Some(3.0), vec![1.0], true, Some(12), Some(14)),
        Wants::From(3.0, vec![1.0])
    );
    // Some volumes asked for: those, and the ones after the 12 known then.
    assert_eq!(
        volumes_wanted(None, vec![2.0, 5.0], true, Some(12), Some(14)),
        Wants::Listed(vec![2.0, 5.0, 13.0, 14.0])
    );
    assert_eq!(
        volumes_wanted(None, vec![2.0], false, Some(12), Some(14)),
        Wants::Listed(vec![2.0])
    );
}

#[test]
fn missing_volumes_are_those_wanted_no_library_has_when_they_can_be_told() {
    assert_eq!(
        missing_volumes(&comic(Wants::All, &[1.0, 2.0]), Some(4)),
        Some(vec![3.0, 4.0])
    );
    assert_eq!(
        missing_volumes(&comic(Wants::From(3.0, vec![1.0]), &[3.0]), Some(4)),
        Some(vec![1.0, 4.0])
    );
    assert_eq!(
        missing_volumes(&comic(Wants::Listed(vec![2.0, 7.0]), &[2.0]), None),
        Some(vec![7.0])
    );
    assert_eq!(
        missing_volumes(&comic(Wants::All, &[1.0, 2.0]), Some(2)),
        Some(Vec::new())
    );
    // How many volumes there are isn't known.
    assert_eq!(missing_volumes(&comic(Wants::All, &[1.0]), None), None);
}
