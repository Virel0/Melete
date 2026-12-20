use super::*;
use crate::probe::AudioStream;

/// Probabilities for `chunks` chunks: 0.9 in the `speech` ranges of chunks, 0.05 elsewhere.
fn heard(chunks: usize, speech: &[Range<usize>]) -> Vec<f32> {
    (0..chunks)
        .map(|i| {
            if speech.iter().any(|s| s.contains(&i)) {
                0.9
            } else {
                0.05
            }
        })
        .collect()
}

/// A list of the one range `range`.
fn only(range: Range<usize>) -> Vec<Range<usize>> {
    std::iter::once(range).collect()
}

/// `seconds` as samples.
fn at(seconds: f64) -> usize {
    (seconds * RATE as f64) as usize
}

#[test]
fn speech_is_found_widened_and_kept_whole_across_short_pauses() {
    let probabilities = heard(1000, &[100..150, 160..200, 400..450]);
    // A third of a second between the first two is a pause in one line; six seconds isn't.
    assert_eq!(
        spans(&probabilities, 1000 * CHUNK),
        [
            100 * CHUNK - ROOM..200 * CHUNK + ROOM,
            400 * CHUNK - ROOM..450 * CHUNK + ROOM
        ]
    );
    assert_eq!(ROOM, at(0.2));
}

#[test]
fn a_click_isnt_speech_and_nothing_reaches_past_the_recording() {
    // A fifth of a second at 1.6 s; speech from the start, and speech to the end.
    let probabilities = heard(313, &[0..10, 50..55, 280..313]);
    assert_eq!(
        spans(&probabilities, 313 * CHUNK),
        [0..10 * CHUNK + ROOM, 280 * CHUNK - ROOM..313 * CHUNK]
    );
    assert!(spans(&heard(313, &[]), 313 * CHUNK).is_empty());
}

#[test]
fn a_dip_that_doesnt_fall_far_doesnt_end_speech() {
    let mut probabilities = heard(200, &only(30..120));
    // A long quiet stretch at 0.4: under where speech starts, over where it stops.
    for p in &mut probabilities[45..85] {
        *p = 0.4;
    }
    assert_eq!(
        spans(&probabilities, 200 * CHUNK),
        only(30 * CHUNK - ROOM..120 * CHUNK + ROOM)
    );
    // Falling under it ends the speech, and over a second of it is no pause.
    for p in &mut probabilities[45..85] {
        *p = 0.3;
    }
    assert_eq!(
        spans(&probabilities, 200 * CHUNK),
        [
            30 * CHUNK - ROOM..45 * CHUNK + ROOM,
            85 * CHUNK - ROOM..120 * CHUNK + ROOM
        ]
    );
}

#[test]
fn joined_speech_is_placed_back_where_it_was_said() {
    let samples: Vec<f32> = (0..at(20.0)).map(|i| i as f32).collect();
    let joined = Joined::of(&samples, &[at(2.0)..at(4.0), at(10.0)..at(11.0)]);
    // Two seconds, a second of quiet, a second.
    assert_eq!(joined.samples.len(), at(4.0));
    assert_eq!(joined.samples[at(2.5)], 0.0);
    assert_eq!(joined.samples[at(3.0)], at(10.0) as f32);
    // Within the first piece, and ending at its end.
    assert_eq!(joined.placed(0.5, 1.5), (2.5, 3.5));
    assert_eq!(joined.placed(1.0, 2.0), (3.0, 4.0));
    // Ending in the quiet: at the end of the speech before it.
    assert_eq!(joined.placed(1.5, 2.5), (3.5, 4.0));
    // Starting in the quiet: at the start of the speech after it.
    assert_eq!(joined.placed(2.5, 3.5), (10.0, 10.5));
    // Past the end of the speech: at its end.
    assert_eq!(joined.placed(3.5, 4.2), (10.5, 11.0));
    assert_eq!(joined.placed(4.5, 5.0), (11.0, 11.0));
    assert_eq!(Joined::of(&samples, &[]).placed(1.0, 2.0), (1.0, 2.0));
}

#[test]
fn a_line_is_tidied_and_never_empty_or_backwards() {
    assert_eq!(Cue::new(1.0, 2.0, "  \n "), None);
    let cue = Cue::new(1.0, 0.5, "  Hello,\n  world ").unwrap();
    assert_eq!(cue.text, "Hello, world");
    assert_eq!((cue.start, cue.end), (1.0, 1.5));
}

#[test]
fn webvtt_has_its_header_times_and_escaped_text() {
    let cues = [
        Cue::new(1.5, 3.25, "Fish & chips <b>now</b>").unwrap(),
        Cue::new(3_723.456, 3_725.0, "--> later").unwrap(),
    ];
    assert_eq!(
        webvtt(&cues, "speech-to-text-1"),
        "WEBVTT\n\nNOTE Made by speech to text (speech-to-text-1) on this server\n\n\
         00:00:01.500 --> 00:00:03.250\nFish &amp; chips &lt;b&gt;now&lt;/b&gt;\n\n\
         01:02:03.456 --> 01:02:05.000\n--&gt; later\n\n"
    );
}

fn track(index: i64, language: Option<&str>, default: bool) -> AudioStream {
    AudioStream {
        index,
        codec: "aac".to_owned(),
        profile: None,
        channels: Some(2),
        channel_layout: None,
        language: language.map(str::to_owned),
        title: None,
        default,
        bit_depth: None,
    }
}

#[test]
fn the_default_audio_track_is_read_else_the_first() {
    let tracks = [track(1, Some("eng"), false), track(2, Some("jpn"), true)];
    assert_eq!(audio_track(&tracks).map(|t| t.index), Some(2));
    assert_eq!(audio_track(&tracks[..1]).map(|t| t.index), Some(1));
    assert_eq!(audio_track(&[]), None);
}

#[test]
fn a_tag_names_the_language_only_when_the_model_knows_it() {
    let codes = ["en", "zh", "de", "fr"];
    assert_eq!(tagged_language(Some("fre"), &codes), Some(3));
    assert_eq!(tagged_language(Some("eng"), &codes), Some(0));
    assert_eq!(tagged_language(Some("en-GB"), &codes), Some(0));
    assert_eq!(tagged_language(Some("und"), &codes), None);
    assert_eq!(tagged_language(Some("jpn"), &codes), None);
    assert_eq!(tagged_language(None, &codes), None);
}

#[test]
fn subtitles_are_off_unless_a_model_is_chosen() {
    assert_eq!(chosen_model(None), None);
    assert_eq!(chosen_model(Some("off")), None);
    assert_eq!(chosen_model(Some("lots")), None);
    assert_eq!(chosen_model(Some("small")), Some(SPEECH_TO_TEXT_TINY));
    assert_eq!(chosen_model(Some("large")), Some(SPEECH_TO_TEXT));
    assert_eq!(SUBTITLES_CHOICES[0].value, "off");
}
