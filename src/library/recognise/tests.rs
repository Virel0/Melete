use super::*;

fn named(season: i64, episode: i64, episode_end: Option<i64>) -> EpisodeNumber {
    EpisodeNumber {
        season,
        episode,
        episode_end,
    }
}

fn titles(list: &[(&str, i64)]) -> Vec<(Vec<String>, i64)> {
    list.iter().map(|(t, id)| (word_list(t), *id)).collect()
}

#[test]
fn titles_say_enough_only_when_long_and_not_placeholders() {
    assert_eq!(
        word_list("That's How Love Starts, Ya Know?"),
        ["that", "s", "how", "love", "starts", "ya", "know"]
    );
    assert!(telling(&word_list("Romance Dawn")));
    assert!(
        telling(&word_list("Showdown!!")),
        "one word of eight letters"
    );
    assert!(!telling(&word_list("Dawn")));
    for placeholder in [
        "Episode 5",
        "Folge 12",
        "Épisode 3",
        "第5話",
        "Episodio 140",
    ] {
        assert!(!telling(&word_list(placeholder)), "{placeholder}");
    }
}

#[test]
fn the_title_is_what_follows_the_season_and_episode() {
    assert_eq!(
        title_words("Show - S12E05 - The Title [1080p]"),
        ["the", "title", "1080p"]
    );
    assert_eq!(
        title_words("Show - S06E05 - 120 - The Title"),
        ["the", "title"]
    );
    assert_eq!(
        title_words("Show.S01E01-E02.Romance.Dawn.WEBDL-1080p"),
        ["romance", "dawn", "webdl", "1080p"]
    );
    assert_eq!(title_words("Show - 2x05 - Title Here"), ["title", "here"]);
    assert!(title_words("Show - S02E01").is_empty());
    assert!(title_words("Show - 05").is_empty());
}

#[test]
fn a_title_in_the_name_says_which_episode_it_is_when_it_is_all_of_it() {
    let titles = titles(&[
        ("Romance Dawn", 1),
        ("Romance Dawn for a New Era", 2),
        ("The Reunion of Heroes! His Name is Fire Fist Ace!", 94),
        ("The End Begins", 50),
        ("Part Two", 60),
        ("Same Name Twice", 7),
        ("Same Name Twice", 8),
    ]);
    let read = |stem: &str| by_title(&titles, stem);
    assert_eq!(
        read("Show - S12E05 - The Reunion of Heroes! His Name is Fire Fist Ace!"),
        Some(94)
    );
    assert_eq!(read("Show.S01E01.Romance.Dawn.1080p.WEB"), Some(1));
    assert_eq!(read("Show - S01E01 - Romance Dawn WEBDL-1080p"), Some(1));
    assert_eq!(
        read("Show - S02E01 - Romance Dawn for a New Era [x265]"),
        Some(2)
    );
    // A title of TMDB's that's only part of the one the name gives isn't it.
    assert_eq!(read("Show - S05E10 - The End Begins Again"), None);
    assert_eq!(read("Show - S07E02 - Part Two of the Storm"), None);
    // Two episodes with the same title: no telling which.
    assert_eq!(read("Show - S03E01 - Same Name Twice"), None);
    // Nothing after the season and episode, or a title TMDB doesn't have.
    assert_eq!(read("Show - S03E01"), None);
    assert_eq!(read("Show - S01E01 - Romance Dawnlight"), None);
    // Before the season and episode is the show's name, not the title.
    assert_eq!(read("Romance Dawn - S03E01"), None);
}

#[test]
fn a_name_in_the_one_numbering_its_files_fit_is_counted_in_the_order() {
    // The order followed has one season of 24; the files are named in seasons of 12.
    let known = Known {
        titles: Vec::new(),
        numbering: (1..=24)
            .map(|n| ((1 + (n - 1) / 12, (n - 1) % 12 + 1), 100 + n))
            .collect(),
        in_order: (1..=24).map(|n| (100 + n, (1, n))).collect(),
    };
    assert_eq!(
        recognise(&known, "Show - S02E01", &named(2, 1, None)),
        Some((1, 13, None, true))
    );
    assert_eq!(
        recognise(&known, "Show - S02E11-E12", &named(2, 11, Some(12))),
        Some((1, 23, Some(24), true))
    );
    // Past the numbering's end, or running across a season of the order: no telling.
    assert_eq!(
        recognise(&known, "Show - S02E13", &named(2, 13, None)),
        None
    );
    let split = Known {
        in_order: (1..=24)
            .map(|n| (100 + n, (1 + (n - 1) / 13, (n - 1) % 13 + 1)))
            .collect(),
        ..known
    };
    assert_eq!(
        recognise(&split, "Show - S02E01-E02", &named(2, 1, Some(2))),
        None
    );
}

#[test]
fn a_title_wins_over_the_numbering_and_one_the_order_leaves_out_is_nowhere() {
    let known = Known {
        titles: titles(&[("The Big One", 999), ("Left Out Of It", 555)]),
        numbering: HashMap::from([((2, 1), 113)]),
        in_order: HashMap::from([(113, (1, 13)), (999, (1, 20))]),
    };
    assert_eq!(
        recognise(&known, "Show - S02E01 - The Big One", &named(2, 1, None)),
        Some((1, 20, None, true))
    );
    assert_eq!(
        recognise(&known, "Show - S02E01 - Left Out Of It", &named(2, 1, None)),
        None
    );
    assert_eq!(
        recognise(&known, "Show - S02E01", &named(2, 1, None)),
        Some((1, 13, None, true))
    );
}

#[test]
fn underscores_stand_for_spaces_before_a_title() {
    assert_eq!(
        title_words("Show_-_S02E36_-_Copy_vs._Copy!_[1080p]"),
        ["copy", "vs", "copy", "1080p"]
    );
}

#[test]
fn a_title_differing_only_by_the_or_a_is_still_that_title() {
    let titles = titles(&[
        ("The Power of Uchiha", 52),
        ("Reunion", 51),
        ("A Long Way Home", 9),
        ("The Long Way", 10),
    ]);
    let read = |stem: &str| by_title(&titles, stem);
    assert_eq!(
        read("Show - S02E20 - The Power of the Uchiha Bluray-1080p"),
        Some(52)
    );
    assert_eq!(read("Show - S02E20 - Power of Uchiha [1080p]"), Some(52));
    assert_eq!(read("Show - S01E09 - Long Way Home"), Some(9));
    // Still all of the title, followed by nothing but release tags.
    assert_eq!(read("Show - S01E10 - The Long Way Home Again"), None);
    assert_eq!(read("Show - S02E20 - The Power of the Uchiha Clan"), None);
    // Leaving the small words out doesn't make a title of none.
    assert_eq!(read("Show - S01E01 - The A"), None);
}
