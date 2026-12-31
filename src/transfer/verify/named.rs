//! Which episodes a video is, by its own name and its release's.

use crate::release::Episodes;

/// Why a lone video named as an episode isn't one the release names; None when it is, or either
/// names none.
pub(super) fn another_episode(name: &str, parsed: &Episodes, release: &Episodes) -> Option<String> {
    let (
        Episodes::Standard { season, episodes },
        Episodes::Standard {
            season: named,
            episodes: all,
        },
    ) = (parsed, release)
    else {
        return None;
    };
    if episodes.is_empty() || all.is_empty() {
        return None;
    }
    let same = season == named && episodes.iter().any(|e| all.contains(e));
    (!same).then(|| {
        format!(
            "{name} is named as episode {} of season {season}, and the release as episode {} of \
             season {named}",
            crate::rss::numbers(episodes),
            crate::rss::numbers(all),
        )
    })
}

/// The season's episodes a video holds: by its own name, or the release's when it's the only
/// video and its name says none.
pub(super) fn episodes_of<'a>(
    parsed: &'a Episodes,
    release: &'a Episodes,
    season: i64,
    only: bool,
) -> Option<&'a [i64]> {
    match (parsed, release) {
        (
            Episodes::Standard {
                season: s,
                episodes,
            },
            _,
        ) if *s == season => Some(episodes.as_slice()),
        (
            Episodes::None,
            Episodes::Standard {
                season: s,
                episodes,
            },
        ) if *s == season && only => Some(episodes.as_slice()),
        _ => None,
    }
    .filter(|e| !e.is_empty())
}
