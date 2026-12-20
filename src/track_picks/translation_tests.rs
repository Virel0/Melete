//! Subtitles the local AI already translated: picked only when nothing a person made is in the
//! viewer's languages, and never over their choice for the series or subtitles turned off.

use super::*;
use crate::probe::AudioStream;

fn lang(code: &str) -> Language {
    Language::parse(code).unwrap()
}

/// An episode in Japanese, with Japanese and English subtitles inside it.
fn episode() -> (MediaInfo, Vec<SubtitleTrack>) {
    let media = MediaInfo {
        container: Some("matroska,webm".into()),
        duration_seconds: Some(1400.0),
        bit_rate: None,
        video: Vec::new(),
        audio: vec![AudioStream {
            index: 1,
            codec: "aac".into(),
            profile: None,
            channels: Some(2),
            channel_layout: None,
            language: Some("jpn".into()),
            title: None,
            default: true,
            bit_depth: None,
        }],
        subtitles: Vec::new(),
    };
    (
        media,
        vec![sub("s2", "jpn", false), sub("s3", "eng", false)],
    )
}

fn sub(track: &str, language: &str, pictures: bool) -> SubtitleTrack {
    SubtitleTrack {
        track: track.into(),
        language: Language::parse(language),
        default: false,
        forced: false,
        hearing_impaired: false,
        text: !pictures,
    }
}

fn reads(subtitles: &[&str], mode: SubtitleMode) -> Preferences {
    Preferences {
        audio: Vec::new(),
        subtitles: subtitles.iter().map(|c| lang(c)).collect(),
        mode,
    }
}

/// (subtitle, its reason)
fn subtitle(
    preferences: &Preferences,
    choice: &SeriesChoice,
    subs: &[SubtitleTrack],
    translations: &[SubtitleTrack],
) -> (Option<String>, &'static str) {
    let (media, _) = episode();
    let pick = pick_with_translations(preferences, choice, Some(&media), (subs, translations));
    (pick.subtitle, pick.subtitle_reason)
}

fn spanish() -> String {
    crate::local_ai::subtitles::track_id("translated:es")
}

#[test]
fn a_translation_is_named_as_the_subtitle_list_names_it() {
    let tracks = machine_translations(["es", "fr"]);
    let named: Vec<(&str, Option<Language>, bool, bool)> = tracks
        .iter()
        .map(|t| (t.track.as_str(), t.language.clone(), t.forced, t.default))
        .collect();
    let french = crate::local_ai::subtitles::track_id("translated:fr");
    assert_eq!(
        named,
        [
            (spanish().as_str(), Some(lang("es")), false, false),
            (french.as_str(), Some(lang("fr")), false, false),
        ]
    );
}

#[test]
fn with_nothing_in_spanish_the_spanish_translation_is_picked_and_says_so() {
    let (_, subs) = episode();
    let none = SeriesChoice::default();
    let translations = machine_translations(["es"]);
    for mode in [SubtitleMode::Foreign, SubtitleMode::Always] {
        assert_eq!(
            subtitle(&reads(&["es"], mode), &none, &subs, &translations),
            (Some(spanish()), MACHINE_TRANSLATION)
        );
    }
    // A translation into another language doesn't stand in.
    let french = machine_translations(["fr"]);
    assert_eq!(
        subtitle(
            &reads(&["es"], SubtitleMode::Foreign),
            &none,
            &subs,
            &french
        ),
        (None, "no_match")
    );
    // Only a translation: still picked.
    assert_eq!(
        subtitle(
            &reads(&["es"], SubtitleMode::Foreign),
            &none,
            &[],
            &translations
        ),
        (Some(spanish()), MACHINE_TRANSLATION)
    );
}

#[test]
fn a_subtitle_a_person_made_in_any_of_the_viewers_languages_wins() {
    let (_, mut subs) = episode();
    let none = SeriesChoice::default();
    let translations = machine_translations(["es"]);
    // English is read too: the English subtitles, not the Spanish translation.
    assert_eq!(
        subtitle(
            &reads(&["es", "en"], SubtitleMode::Foreign),
            &none,
            &subs,
            &translations
        ),
        (Some("s3".into()), "foreign_audio")
    );
    // Spanish made by a person, even as pictures, over the translation.
    subs.push(sub("s4", "spa", true));
    assert_eq!(
        subtitle(
            &reads(&["es"], SubtitleMode::Always),
            &none,
            &subs,
            &translations
        ),
        (Some("s4".into()), "always")
    );
}

#[test]
fn the_series_choice_and_subtitles_off_win_over_a_translation() {
    let (_, subs) = episode();
    let translations = machine_translations(["es"]);
    let spanish_reader = reads(&["es"], SubtitleMode::Foreign);
    let off = SeriesChoice {
        audio: None,
        subtitles: Some(SubtitleChoice::Off),
    };
    assert_eq!(
        subtitle(&spanish_reader, &off, &subs, &translations),
        (None, "series_choice")
    );
    let english = SeriesChoice {
        audio: None,
        subtitles: Some(SubtitleChoice::On {
            language: lang("en"),
            forced: false,
            hearing_impaired: false,
        }),
    };
    assert_eq!(
        subtitle(&spanish_reader, &english, &subs, &translations),
        (Some("s3".into()), "series_choice")
    );
    let none = SeriesChoice::default();
    assert_eq!(
        subtitle(
            &reads(&["es"], SubtitleMode::Off),
            &none,
            &subs,
            &translations
        ),
        (None, "off")
    );
    // Only forced subtitles wanted: a translation is never forced.
    assert_eq!(
        subtitle(
            &reads(&["es"], SubtitleMode::Forced),
            &none,
            &subs,
            &translations
        ),
        (None, "no_match")
    );
}

#[test]
fn spanish_chosen_in_the_series_takes_the_translation_where_no_episode_track_is_spanish() {
    let (_, subs) = episode();
    let translations = machine_translations(["es"]);
    let spanish_choice = |forced| SeriesChoice {
        audio: None,
        subtitles: Some(SubtitleChoice::On {
            language: lang("es"),
            forced,
            hearing_impaired: false,
        }),
    };
    // Whatever the viewer's languages say.
    let english_reader = reads(&["en"], SubtitleMode::Foreign);
    assert_eq!(
        subtitle(
            &english_reader,
            &spanish_choice(false),
            &subs,
            &translations
        ),
        (Some(spanish()), MACHINE_TRANSLATION)
    );
    // Spanish signs were chosen: a translation isn't signs, so the viewer's languages decide.
    assert_eq!(
        subtitle(&english_reader, &spanish_choice(true), &subs, &translations),
        (Some("s3".into()), "foreign_audio")
    );
}
