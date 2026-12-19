//! What a mix's rules are is Helicon's shared answer, tested there; here, that Melete's own
//! check of a smart playlist accepts every rule set it makes, for every kind of rule, so none
//! is ever refused on this server.

use helicon_answers::mix::{History, Length, NOTHING_READ};

use super::*;

fn genres(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

/// The mix for `asked` and `description`, after checking it has no names, refused nothing,
/// and is a rule set Melete itself accepts.
fn made(asked: &Asked, description: &str) -> serde_json::Value {
    let mix = rules(asked, description);
    assert!(mix.names.is_empty());
    assert_eq!(mix.rejected, Vec::<String>::new());
    let set = mix.rules.expect("a mix always has rules");
    Rules::from_json(&set).expect("Melete accepts every rule set it makes");
    set
}

#[test]
fn melete_accepts_every_rule_set_a_mix_makes() {
    let head = |genres: Vec<String>, length, history| Asked {
        genres,
        length,
        history,
    };
    let cases = [
        (
            head(genres(&["Jazz", "Lo-Fi", "Soul", "Funk"]), None, None),
            "rainy Sunday",
        ),
        (head(genres(&["Ambient"]), None, None), "music to sleep to"),
        (
            head(
                genres(&["Synthpop", "New Wave"]),
                Some(Length::Over(5)),
                None,
            ),
            "late-night 80s synth, nothing over 5 minutes",
        ),
        (Asked::default(), "songs between 1995 and 2000"),
        (Asked::default(), "chansons depuis 2010"),
        (
            head(Vec::new(), Some(Length::Over(10)), None),
            "songs no longer than 4 minutes",
        ),
        (
            head(Vec::new(), Some(Length::Under(3)), None),
            "des morceaux de plus de 8 minutes",
        ),
        (Asked::default(), "at least 3 minutes and under 6 minutes"),
        (
            head(Vec::new(), Some(Length::Over(7)), None),
            "long instrumental journeys",
        ),
        (
            head(Vec::new(), None, Some(History::Favourites)),
            "my favourites",
        ),
    ];
    for (asked, description) in cases {
        made(&asked, description);
    }
    let lengths = [Some(Length::Under(3)), Some(Length::Over(10))];
    let histories = [
        Some(History::Favourites),
        Some(History::RarelyPlayed),
        Some(History::NotLately),
        Some(History::NeverPlayed),
    ];
    for (length, history) in lengths
        .into_iter()
        .map(|l| (l, None))
        .chain(histories.into_iter().map(|h| (None, h)))
    {
        made(
            &head(genres(&["Rock", "Metal"]), length, history),
            "something",
        );
    }
}

#[test]
fn reading_nothing_gives_no_rules_and_says_why() {
    let mix = rules(&Asked::default(), "something nice");
    assert_eq!(mix.rules, None);
    assert_eq!(mix.rejected, [NOTHING_READ]);
}
