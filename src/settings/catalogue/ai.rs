//! OpenRouter's settings, shown on the AI page with the local AI's: its key and model, its
//! switch, AI picks, and search memory.

use super::*;

pub(super) const OPENROUTER: Service = Service {
    key: "openrouter",
    name: "OpenRouter",
    group: Group::Ai,
    purpose: "AI outside this server, for finding by description, mixes and picks",
    about: "Finding movies, series and music by describing them, and mixes from a mood, with one key on the server so no device needs its own. What someone types to describe what they're after goes to OpenRouter and the model it picks; for music, also the names of the library's genres they may see, so the model uses the library's own; nothing else about the library or who asked. With AI picks on, \"Featured for you\" and titles like one are chosen there too: for each person, the titles they finished or are watching recently (about 15) with their year and up to three genres, and candidate titles from the library they may see, each with its year, up to three genres and a premise of about 12 words; with trending and similar titles on (TMDB's settings), also up to 20 of this week's trending titles not in the library that they may be shown, told the same way, which they may then ask for. Never a name, an account, a file path or anything else about the household. OpenRouter is asked to use only providers that don't keep or train on it. Each search or mix costs a little on the OpenRouter account; each user may make 30 an hour. Picks are kept and made again at most once a day for each person while what they watch stays the same, and titles like one once a week; each person may start 30 such requests an hour, and at most 2 run at once. Turned off, nothing at all is sent to OpenRouter, and the key stays on the server, so it can be turned on again without entering it; removing the key turns it off too, and clears the model.",
    fields: &[
        field(
            "MELETE_OPENROUTER_KEY",
            "API key",
            "From your OpenRouter account's Keys page. Set a credit limit on it there.",
            Input::Secret,
        )
        .needed_by(&["MELETE_OPENROUTER_MODEL"]),
        field(
            "MELETE_OPENROUTER_MODEL",
            "Model",
            "An OpenRouter model id. Empty: openrouter/auto, which picks one for each request.",
            Input::Text,
        ),
        field(
            "MELETE_OPENROUTER",
            "Use OpenRouter",
            "Off: nothing is sent to OpenRouter, and the key stays stored for turning it on again. On by default once a key is set.",
            Input::Toggle { on: "on" },
        )
        .defaulting_to("on"),
        field(
            "MELETE_AI_PICKS",
            "AI picks",
            "\"Featured for you\" and titles like one, chosen by the model. Off by default: each person's recent viewing goes to OpenRouter, as above.",
            Input::Toggle { on: "on" },
        ),
        field(
            "MELETE_SEARCH_MEMORY",
            "Search memory",
            "What each person opens and watches after a search by description, on either engine, moves it up a few places the next time they search the same words. On by default. Each person's own, kept on the server for a year and never sent anywhere; anyone can clear theirs on their Account page. Turning it off forgets it all.",
            Input::Choice {
                options: crate::settings::SEARCH_MEMORY_CHOICES,
            },
        ),
    ],
};
