//! Which engine answers each AI feature now: the local AI on this server, OpenRouter outside
//! it, or neither, and what leaves the server for it. The AI settings page lists them, so an
//! admin needn't work it out from both engines' settings.

use std::path::Path;

use serde::Serialize;
use sqlx::SqlitePool;

use crate::local_ai::mix::Mixer;
use crate::local_ai::search::Searcher;
use crate::local_ai::sound::search::SoundSearcher;

/// The engine a feature uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    /// The local AI, on this server.
    Local,
    /// OpenRouter, outside it.
    Openrouter,
    /// Neither: the feature is off.
    Off,
}

/// The local AI's side of one feature.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Here {
    /// Whether its settings ask for it here: the local AI on, the feature on, and not handed
    /// to OpenRouter.
    pub wanted: bool,
    /// Whether it answers here now: wanted, in a build with the local AI, with its models'
    /// files ready.
    pub ready: bool,
}

/// What decides the engines.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Facts {
    /// Whether this build runs models.
    pub built: bool,
    /// Whether OpenRouter is set up: its key is set.
    pub openrouter: bool,
    /// Whether AI picks are on (`MELETE_AI_PICKS`), which OpenRouter's picks need.
    pub ai_picks: bool,
    /// Finding movies and series by description.
    pub search: Here,
    /// Mixes from a mood.
    pub mixes: Here,
    /// "Featured for you" and titles like one.
    pub picks: Here,
    /// Finding music by its sound.
    pub sound: Here,
    /// Subtitles made from speech.
    pub subtitles: Here,
    /// Subtitles translated when asked.
    pub translation: Here,
}

/// One AI feature as it stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Feature {
    /// Its id, e.g. "search".
    pub key: &'static str,
    /// What an admin calls it.
    pub name: &'static str,
    /// The engine it uses now.
    pub engine: Engine,
    /// What leaves the server for it now, in a sentence.
    pub sends: &'static str,
    /// Why it isn't where its settings ask for, or what would turn it on, when there's
    /// something to say.
    pub note: Option<&'static str>,
}

/// What leaves the server for a feature on the local AI, or one that's off.
const NOTHING_HERE: &str = "Nothing: it runs on this server.";
const NOTHING: &str = "Nothing.";

/// What OpenRouter is sent for a search or a mix from words.
const WORDS_AND_GENRES: &str = "The words typed, and the names of the library's genres the person may see, go to OpenRouter and the model it picks. Nothing about who asked.";

/// Why a feature asked of the local AI doesn't run there.
const NOT_BUILT: &str = "Set to run on the local AI, which this build doesn't have: it needs Melete's image tagged -ai.";
const NOT_READY: &str =
    "Set to run on the local AI, which is waiting for its model files in the models folder.";

/// Each AI feature, the engine it uses as `facts` stand, and what leaves the server for it.
pub fn features(facts: &Facts) -> Vec<Feature> {
    // The local AI when it answers, else OpenRouter when `outside` allows it, else off; and
    // why it isn't on the local AI when that was asked for.
    let pick = |here: Here, outside: bool, sends: &'static str| {
        let (engine, sends) = if here.ready {
            (Engine::Local, NOTHING_HERE)
        } else if outside {
            (Engine::Openrouter, sends)
        } else {
            (Engine::Off, NOTHING)
        };
        let note = match (here.wanted, here.ready) {
            (true, false) if !facts.built => Some(NOT_BUILT),
            (true, false) => Some(NOT_READY),
            _ => None,
        };
        (engine, sends, note)
    };
    let feature = |key, name, (engine, sends, note)| Feature {
        key,
        name,
        engine,
        sends,
        note,
    };
    let mut picks = pick(
        facts.picks,
        facts.openrouter && facts.ai_picks,
        "For each person, about 15 titles they finished or are watching, and titles from the library they may see, each with its year, up to three genres and a short premise, go to OpenRouter; with trending titles on, up to 20 trending titles not in the library too. Never a name or an account.",
    );
    if picks.0 == Engine::Off && picks.2.is_none() && facts.openrouter {
        picks.2 = Some("Turn on AI picks under OpenRouter to have them chosen there.");
    }
    vec![
        feature(
            "search",
            "Finding movies and series by description",
            pick(
                facts.search,
                facts.openrouter,
                "The words typed go to OpenRouter and the model it picks. Nothing about the library or who asked.",
            ),
        ),
        feature(
            "music_search",
            "Finding music by description",
            // Read by the mix-rules head, so it goes where mixes go.
            pick(facts.mixes, facts.openrouter, WORDS_AND_GENRES),
        ),
        feature(
            "mixes",
            "Mixes from a mood",
            pick(facts.mixes, facts.openrouter, WORDS_AND_GENRES),
        ),
        feature("picks", "Featured for you and titles like one", picks),
        feature(
            "sound",
            "Finding music by its sound",
            pick(facts.sound, false, NOTHING),
        ),
        feature(
            "subtitles",
            "Subtitles from speech",
            pick(facts.subtitles, false, NOTHING),
        ),
        feature(
            "translation",
            "Translating subtitles",
            pick(facts.translation, false, NOTHING),
        ),
    ]
}

/// Whether `name` hands its feature to OpenRouter.
async fn handed(pool: &SqlitePool, name: &str) -> sqlx::Result<bool> {
    Ok(crate::settings::value(pool, name).await?.as_deref() == Some("openrouter"))
}

/// The facts as the settings stand, with the models in `folder` and OpenRouter set up or not.
///
/// # Errors
///
/// When the settings can't be read.
pub async fn facts(pool: &SqlitePool, folder: &Path, openrouter: bool) -> sqlx::Result<Facts> {
    let built = crate::local_ai::BUILT;
    let on = crate::local_ai::on(pool).await?;
    let searcher = Searcher::default();
    let search = Here {
        wanted: on && !handed(pool, crate::local_ai::search::SEARCH_SETTING).await?,
        ready: searcher.answers(pool, folder).await?,
    };
    let mixes = Here {
        wanted: on && !handed(pool, crate::local_ai::mix::MIX_SETTING).await?,
        ready: Mixer::default().answers(&searcher, pool, folder).await?,
    };
    // Picks read the titles' vectors, and load no model of their own.
    let picks = Here {
        wanted: on && !handed(pool, crate::local_ai::taste::PICKS_SETTING).await?,
        ready: crate::local_ai::taste::answers(pool).await?,
    };
    let sound = Here {
        wanted: crate::local_ai::sound::on(pool).await?,
        ready: SoundSearcher::default().answers(pool, folder).await?,
    };
    // Subtitles and translations wait for their models in a queue, and load them only then.
    let subtitles_on = on
        && crate::settings::value(pool, crate::local_ai::subtitles::SUBTITLES_SETTING)
            .await?
            .is_some_and(|v| v != "off");
    let translating = crate::local_ai::translating::on(pool).await?;
    Ok(Facts {
        built,
        openrouter,
        ai_picks: crate::ai_picks::on(pool).await?,
        search,
        mixes,
        picks,
        sound,
        subtitles: Here {
            wanted: subtitles_on,
            ready: built && subtitles_on,
        },
        translation: Here {
            wanted: translating,
            ready: built && translating,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The engine of each feature, by key.
    fn engines(facts: &Facts) -> Vec<(&'static str, Engine)> {
        features(facts).iter().map(|f| (f.key, f.engine)).collect()
    }

    const LOCAL: Here = Here {
        wanted: true,
        ready: true,
    };

    #[test]
    fn everything_is_off_with_neither_engine() {
        let all = features(&Facts::default());
        assert_eq!(all.len(), 7);
        for f in &all {
            assert_eq!(f.engine, Engine::Off, "{}", f.key);
            assert_eq!(f.sends, "Nothing.", "{}", f.key);
            assert_eq!(f.note, None, "{}", f.key);
        }
    }

    #[test]
    fn the_local_ai_answers_first_and_sends_nothing() {
        let facts = Facts {
            built: true,
            openrouter: true,
            ai_picks: true,
            search: LOCAL,
            mixes: LOCAL,
            picks: LOCAL,
            sound: LOCAL,
            subtitles: LOCAL,
            translation: LOCAL,
        };
        assert_eq!(
            engines(&facts),
            [
                ("search", Engine::Local),
                ("music_search", Engine::Local),
                ("mixes", Engine::Local),
                ("picks", Engine::Local),
                ("sound", Engine::Local),
                ("subtitles", Engine::Local),
                ("translation", Engine::Local),
            ]
        );
        for f in features(&facts) {
            if f.engine == Engine::Local {
                assert_eq!(f.sends, "Nothing: it runs on this server.", "{}", f.key);
            }
        }
    }

    #[test]
    fn openrouter_answers_what_the_local_ai_doesnt_and_says_what_it_is_sent() {
        let facts = Facts {
            openrouter: true,
            ..Facts::default()
        };
        assert_eq!(
            engines(&facts),
            [
                ("search", Engine::Openrouter),
                ("music_search", Engine::Openrouter),
                ("mixes", Engine::Openrouter),
                ("picks", Engine::Off),
                ("sound", Engine::Off),
                ("subtitles", Engine::Off),
                ("translation", Engine::Off),
            ]
        );
        let all = features(&facts);
        assert!(all[0].sends.starts_with("The words typed go to OpenRouter"));
        assert_eq!(
            all[3].note,
            Some("Turn on AI picks under OpenRouter to have them chosen there.")
        );
        let picks = Facts {
            ai_picks: true,
            ..facts
        };
        let all = features(&picks);
        assert_eq!(all[3].engine, Engine::Openrouter);
        assert!(all[3].sends.contains("Never a name or an account"));
        assert_eq!(all[3].note, None);
    }

    /// Asked of the local AI but not answered there: said why, and OpenRouter answers if it's
    /// set up.
    #[test]
    fn a_feature_waiting_for_the_local_ai_says_why() {
        let waiting = Here {
            wanted: true,
            ready: false,
        };
        let facts = Facts {
            built: true,
            search: waiting,
            sound: waiting,
            ..Facts::default()
        };
        let all = features(&facts);
        assert_eq!((all[0].engine, all[0].note), (Engine::Off, Some(NOT_READY)));
        assert_eq!((all[4].engine, all[4].note), (Engine::Off, Some(NOT_READY)));
        let outside = features(&Facts {
            openrouter: true,
            ..facts
        });
        assert_eq!(
            (outside[0].engine, outside[0].note),
            (Engine::Openrouter, Some(NOT_READY))
        );
        let unbuilt = features(&Facts {
            built: false,
            ..facts
        });
        assert_eq!(unbuilt[0].note, Some(NOT_BUILT));
    }

    #[tokio::test]
    async fn the_settings_say_which_engine_is_asked_for() {
        let pool = crate::db::open_in_memory().await;
        let folder = Path::new("/path/to/no/models");
        assert_eq!(
            facts(&pool, folder, false).await.unwrap(),
            Facts {
                built: crate::local_ai::BUILT,
                ..Facts::default()
            }
        );
        for (name, value) in [
            ("MELETE_LOCAL_AI", "on"),
            (crate::local_ai::search::SEARCH_SETTING, "openrouter"),
            ("MELETE_AI_PICKS", "on"),
            (crate::local_ai::subtitles::SUBTITLES_SETTING, "small"),
        ] {
            sqlx::query("INSERT INTO settings (name, value, updated_at) VALUES (?, ?, 0)")
                .bind(name)
                .bind(value)
                .execute(&pool)
                .await
                .unwrap();
        }
        let facts = facts(&pool, folder, true).await.unwrap();
        assert!(facts.openrouter && facts.ai_picks);
        assert!(!facts.search.wanted, "handed to OpenRouter");
        assert!(facts.mixes.wanted && !facts.mixes.ready, "no model files");
        assert!(facts.picks.wanted);
        assert_eq!(facts.picks.ready, crate::local_ai::BUILT);
        assert!(facts.subtitles.wanted);
        assert!(!facts.translation.wanted && !facts.sound.wanted);
    }
}
