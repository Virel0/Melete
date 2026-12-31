//! A show's own audio choice: the language its episodes should have, used over its profile's.
//! A file whose audio tracks are all known and none is that language is below the cutoff, and a
//! release in that language replaces it when its quality is allowed and its resolution is at or
//! above the show's limit: one step below the file's own by default (2160p to 1080p, never to
//! 720p), or a resolution set for the show. A file whose audio languages aren't all known is
//! never replaced for its language.

use super::decide::Existing;
use super::quality;

/// The resolutions a limit steps through, lowest first.
pub const RESOLUTIONS: [i64; 5] = [480, 576, 720, 1080, 2160];

/// A show's own audio choice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioChoice {
    /// The language wanted, as Melete compares it ("en").
    pub language: String,
    /// The lowest resolution a release in it may have to replace a file without it; None for
    /// one step below the file's.
    pub lowest: Option<i64>,
}

impl AudioChoice {
    /// Whether `existing` lacks the chosen language: every one of its audio tracks has a known
    /// language and none is it. False when any track's language isn't known.
    pub fn lacked_by(&self, existing: &Existing) -> bool {
        existing
            .languages
            .as_ref()
            .is_some_and(|known| !known.contains(&self.language))
    }

    /// Why a release of `quality` in the chosen language doesn't replace `existing`;
    /// None when it does. Only asked of a file that lacks the chosen language and a release in
    /// it (see [`AudioChoice::applies`]). An unknown resolution, the release's or (with no
    /// limit set for the show) the file's, refuses it.
    pub fn rejection(&self, quality: &str, existing: &Existing) -> Option<String> {
        let resolution = resolution_of(quality);
        if resolution == 0 {
            return Some(format!(
                "{quality}'s resolution isn't known, so it can't be held to the lowest quality \
                 to accept for {} audio",
                self.language
            ));
        }
        let limit = match (self.lowest, resolution_of(&existing.quality)) {
            (Some(lowest), _) => lowest,
            (None, 0) => {
                return Some(format!(
                    "the file's resolution isn't known ({}), so set a lowest quality for this \
                     show",
                    existing.quality
                ));
            }
            (None, file) => step_below(file),
        };
        (resolution < limit).then(|| {
            format!(
                "{quality} is below {limit}p, the lowest quality to accept for {} audio over \
                 the file there ({})",
                self.language, existing.quality
            )
        })
    }

    /// Whether the chosen language decides between a release in `languages` and `existing`:
    /// the file lacks it and the release has it.
    pub fn applies(&self, languages: &[String], existing: &Existing) -> bool {
        self.lacked_by(existing) && languages.contains(&self.language)
    }
}

/// A quality's resolution in lines; 0 when unknown.
fn resolution_of(quality: &str) -> i64 {
    quality::find(quality).map_or(0, |q| q.resolution)
}

/// The resolution one step below `resolution`; 0 (any) below the lowest.
fn step_below(resolution: i64) -> i64 {
    RESOLUTIONS
        .iter()
        .rev()
        .find(|r| **r < resolution)
        .copied()
        .unwrap_or(0)
}

/// The languages of a file's audio tracks from its probe's JSON, as Melete compares them; None
/// when it has none, or any track's language isn't known ("und", missing).
pub fn of_probe(probe: &str) -> Option<Vec<String>> {
    let info: crate::probe::MediaInfo = serde_json::from_str(probe).ok()?;
    if info.audio.is_empty() {
        return None;
    }
    info.audio
        .iter()
        .map(|a| {
            a.language
                .as_deref()
                .and_then(crate::languages::Language::parse)
                .map(|l| l.base)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn existing(quality: &str, languages: Option<&[&str]>) -> Existing {
        Existing {
            quality: quality.into(),
            proper: 0,
            repacks: 0,
            group: None,
            score: 0,
            languages: languages.map(|ls| ls.iter().map(|l| (*l).to_owned()).collect()),
        }
    }

    /// A Sonarr profile taking 720p, 1080p and 2160p, upgraded until 2160p, any language; with
    /// the show's own choice of `audio` as [`crate::search::profile_for`] sets it.
    async fn profile_with(audio: Option<AudioChoice>) -> super::super::Loaded {
        use super::super::edit::{ItemInput, ProfileInput, create_profile};
        let pool = crate::db::open_in_memory().await;
        let tier = |resolution: &str| ItemInput {
            name: resolution.into(),
            qualities: ["WEBDL", "Bluray"]
                .iter()
                .map(|kind| format!("{kind}-{resolution}"))
                .collect(),
            allowed: true,
        };
        let input = ProfileInput {
            source: "sonarr".into(),
            service: None,
            name: "Any".into(),
            upgrade_allowed: true,
            cutoff: "2160p".into(),
            min_format_score: 0,
            cutoff_format_score: 0,
            min_upgrade_format_score: 1,
            language: Some("any".into()),
            minimum_availability: None,
            subtitles_language: None,
            items: vec![tier("720p"), tier("1080p"), tier("2160p")],
            formats: Vec::new(),
        };
        let id = create_profile(&pool, &input).await.unwrap().unwrap();
        let mut profile = super::super::load(&pool, id).await.unwrap().unwrap();
        if let Some(audio) = &audio {
            profile.profile.language = Some(audio.language.clone());
        }
        profile.audio = audio;
        profile
    }

    /// The decision on a release named `name` whose audio is `language`, over `on_disk`.
    fn decide(
        profile: &super::super::Loaded,
        name: &str,
        language: &str,
        on_disk: &Existing,
    ) -> super::super::decide::Decision {
        let parsed = crate::release::parse(name);
        let facts = super::super::formats::Facts::new(name, &parsed, None, &[], Some(language));
        profile.decide(&facts, Some(on_disk))
    }

    #[tokio::test]
    async fn a_dub_replaces_a_file_without_it_down_to_the_shows_limit() {
        let english = AudioChoice {
            language: "en".into(),
            lowest: None,
        };
        let profile = profile_with(Some(english.clone())).await;
        let japanese_4k = existing("Bluray-2160p", Some(&["ja"]));
        assert!(profile.cutoff_unmet(&japanese_4k));
        let web_1080 = "Show.S01E01.1080p.WEB-DL.H264-GRP";
        let web_720 = "Show.S01E01.720p.WEB-DL.H264-GRP";
        let d = decide(&profile, web_1080, "en", &japanese_4k);
        assert!(d.accepted, "{:?}", d.rejections);
        let d = decide(&profile, web_720, "en", &japanese_4k);
        assert_eq!(
            d.rejections,
            [
                "WEBDL-720p is below 1080p, the lowest quality to accept for en audio over the \
                 file there (Bluray-2160p)"
            ]
        );
        // Still the language first: a Japanese one isn't taken at all.
        let d = decide(&profile, web_1080, "ja", &japanese_4k);
        assert!(!d.accepted);

        // A limit set for the show: down to 720p.
        let to_720 = profile_with(Some(AudioChoice {
            lowest: Some(720),
            ..english.clone()
        }))
        .await;
        assert!(decide(&to_720, web_720, "en", &japanese_4k).accepted);

        // Languages not all known, or the chosen one there: never replaced for the language.
        for on_disk in [
            existing("Bluray-2160p", None),
            existing("Bluray-2160p", Some(&["ja", "en"])),
        ] {
            assert!(!profile.cutoff_unmet(&on_disk));
            let d = decide(&profile, web_1080, "en", &on_disk);
            assert_eq!(
                d.rejections,
                ["the existing file's quality (Bluray-2160p) is better"]
            );
        }
        // Without the show's own choice, nothing changes.
        let plain = profile_with(None).await;
        assert!(!plain.cutoff_unmet(&japanese_4k));
        assert!(!decide(&plain, web_1080, "en", &japanese_4k).accepted);
    }

    #[test]
    fn the_dub_may_go_one_step_below_the_file_by_default() {
        let english = AudioChoice {
            language: "en".into(),
            lowest: None,
        };
        let japanese_4k = existing("Bluray-2160p", Some(&["ja"]));
        assert!(english.rejection("WEBDL-1080p", &japanese_4k).is_none());
        assert_eq!(
            english.rejection("WEBDL-720p", &japanese_4k).as_deref(),
            Some(
                "WEBDL-720p is below 1080p, the lowest quality to accept for en audio over the \
                 file there (Bluray-2160p)"
            )
        );
        let japanese_1080 = existing("Bluray-1080p", Some(&["ja"]));
        assert!(english.rejection("WEBDL-720p", &japanese_1080).is_none());
        // A limit set for the show instead.
        let to_720 = AudioChoice {
            lowest: Some(720),
            ..english.clone()
        };
        assert!(to_720.rejection("WEBDL-720p", &japanese_4k).is_none());
        assert!(to_720.rejection("SDTV", &japanese_4k).is_some());
        // Unknown resolutions refuse: the file's, with no limit set for the show...
        let unknown = existing("Unknown", Some(&["ja"]));
        assert_eq!(
            english.rejection("WEBDL-1080p", &unknown).as_deref(),
            Some(
                "the file's resolution isn't known (Unknown), so set a lowest quality for this \
                 show"
            )
        );
        assert!(to_720.rejection("WEBDL-1080p", &unknown).is_none());
        // ...and the release's, whatever the limit.
        for choice in [&english, &to_720] {
            assert_eq!(
                choice.rejection("Unknown", &japanese_4k).as_deref(),
                Some(
                    "Unknown's resolution isn't known, so it can't be held to the lowest quality \
                     to accept for en audio"
                )
            );
        }
    }

    #[test]
    fn only_a_file_whose_every_track_is_known_lacks_the_language() {
        let english = AudioChoice {
            language: "en".into(),
            lowest: None,
        };
        let en = ["en".to_owned()];
        assert!(english.applies(&en, &existing("Bluray-1080p", Some(&["ja"]))));
        assert!(!english.applies(&en, &existing("Bluray-1080p", Some(&["ja", "en"]))));
        assert!(!english.applies(&en, &existing("Bluray-1080p", None)));
        // A release without it doesn't count.
        assert!(!english.applies(&["ja".into()], &existing("Bluray-1080p", Some(&["ja"]))));
    }

    #[test]
    fn a_probes_languages_are_known_only_when_every_track_says() {
        let probe = |tracks: &str| {
            format!(
                r#"{{"container":"matroska,webm","duration_seconds":1.0,"bit_rate":null,
                    "video":[],"audio":[{tracks}],"subtitles":[]}}"#
            )
        };
        let track = |language: &str| {
            format!(
                r#"{{"index":1,"codec":"aac","profile":null,"channels":2,"channel_layout":null,
                    "language":{language},"title":null,"default":true}}"#
            )
        };
        assert_eq!(
            of_probe(&probe(&format!(
                "{},{}",
                track("\"jpn\""),
                track("\"eng\"")
            ))),
            Some(vec!["ja".to_owned(), "en".to_owned()])
        );
        assert_eq!(
            of_probe(&probe(&format!("{},{}", track("\"jpn\""), track("null")))),
            None
        );
        assert_eq!(of_probe(&probe(&track("\"und\""))), None);
        assert_eq!(of_probe(&probe("")), None);
    }
}
