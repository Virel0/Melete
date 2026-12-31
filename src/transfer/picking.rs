//! Which of a download's files are fetched, and where it goes: the plan, by extension, track and
//! cover; a movie's or season's extras go in its `Extras` folder.

use std::collections::{BTreeMap, HashSet};

use super::*;

/// Recheck stored downloads before any transfer, including books and comics.
pub(super) fn reserved(row: &Row, seedbox: &Seedbox) -> bool {
    row.save_path.as_deref().is_some_and(|path| {
        crate::deluge::streaming::reserved(path)
            || seedbox
                .sftp_path(path)
                .as_deref()
                .is_some_and(crate::deluge::streaming::reserved)
    })
}

/// Works out where a download goes and which of its files are fetched.
pub(super) async fn plan(
    pool: &SqlitePool,
    seedbox: &Seedbox,
    row: &Row,
) -> anyhow::Result<Result<Plan, Stop>> {
    // Every series download names its season; one that doesn't (its episode left out by the
    // order its series follows now) would go loose in the series' folder, its running time
    // unchecked.
    if row.wanted_series_id.is_some() && row.season.is_none() {
        return Ok(Err(Stop::Fail(
            "it names no season of its series (the order the series follows now leaves its \
             episode out), so it isn't brought home"
                .into(),
        )));
    }
    let Some((root, dir)) = destination(pool, row).await? else {
        return Ok(Err(Stop::Fail(
            "it isn't for a wanted title with a library any more, so there's nowhere to put it"
                .into(),
        )));
    };
    let (Some(save_path), Some(files)) = (row.save_path.as_deref(), row.files.as_deref()) else {
        return Ok(Err(Stop::Fail(
            "Deluge didn't say where its files are".into(),
        )));
    };
    let Some(remote_dir) = seedbox.sftp_path(save_path) else {
        return Ok(Err(Stop::Fail(format!(
            "Deluge keeps it in {save_path}, outside the folder MELETE_SEEDBOX_PATHS maps"
        ))));
    };
    let files: Vec<TorrentFile> = serde_json::from_str(files)?;
    if let Err(stop) = super::books::odd_paths(&files) {
        return Ok(Err(stop));
    }
    let paths: Vec<(&TorrentFile, Vec<&str>)> = files
        .iter()
        .map(|file| (file, file.path.split('/').collect()))
        .collect();
    if let Some(stop) = parts::numbered_within(pool, row, &paths).await? {
        return Ok(Err(stop));
    }
    let shared = shared_folder(row, &paths);
    let film = film(row, &paths);
    let only = match taken(pool, row).await? {
        Ok(only) => only,
        Err(stop) => return Ok(Err(stop)),
    };
    // A pack taken for its season brings home one copy of each of its episodes.
    let (kept, unclear) = match &only {
        Some(only) => {
            let (kept, unclear) = only.kept(&paths);
            (Some(kept), unclear)
        }
        None => (None, Vec::new()),
    };
    let naming = names::Naming::of(row, &paths);
    let mut planned: Vec<Planned> = Vec::new();
    // Subtitles by a name others of a pack have too ("2_English.srt"), which no folder says the
    // episode of.
    let mut unclear_subtitles: HashSet<String> = HashSet::new();
    for (i, (file, parts)) in paths.iter().enumerate() {
        let (folders, name) = parts.split_at(parts.len() - 1);
        let name = name[0];
        let wanted = naming.wants(file, parts);
        if kept.as_ref().is_some_and(|kept| !kept.contains(&i)) {
            continue;
        }
        let folder = match shared {
            None if wanted && is_extra(parts) && film != Some(file.path.as_str()) => {
                EXTRAS.to_owned()
            }
            None if wanted => String::new(),
            Some(shared) if is_track(parts) => folders[shared.len()..].join("/"),
            Some(shared) if is_cover(name) && folders == shared => String::new(),
            _ => continue,
        };
        let name = shared.map_or_else(|| naming.name(parts), |_| name.to_owned());
        if planned.iter().any(|p| p.folder == folder && p.name == name) {
            if has_extension(&name, SUBTITLES) {
                unclear_subtitles.insert(name);
                continue;
            }
            return Ok(Err(Stop::Fail(format!(
                "two of its files are named {name}"
            ))));
        }
        planned.push(Planned {
            remote: format!("{}/{}", remote_dir.trim_end_matches('/'), file.path),
            size: u64::try_from(file.size).unwrap_or_default(),
            folder,
            name,
        });
    }
    // Beside one video the first is as good as any; among several, none can be told to be its.
    let videos = planned.iter().filter(|p| has_extension(&p.name, VIDEO));
    if videos.count() > 1 {
        planned.retain(|p| !unclear_subtitles.contains(&p.name));
    }
    if let Some(stop) = nothing_to_import(row, &planned, shared.is_some(), only.as_ref(), &unclear)
    {
        return Ok(Err(stop));
    }
    Ok(Ok(Plan {
        root,
        dir,
        files: planned,
    }))
}

/// An album keeps its disc folders: a track goes in its folder below the one all the tracks
/// share, which this is. Anything else goes straight in the title's folder (None).
fn shared_folder<'a>(
    row: &Row,
    paths: &'a [(&TorrentFile, Vec<&'a str>)],
) -> Option<&'a [&'a str]> {
    row.wanted_album_id.map(|_| {
        paths
            .iter()
            .filter(|(_, parts)| is_track(parts))
            .map(|(_, parts)| &parts[..parts.len() - 1])
            .reduce(|shared, folder| {
                let same = shared
                    .iter()
                    .zip(folder)
                    .take_while(|(a, b)| a == b)
                    .count();
                &shared[..same]
            })
            .unwrap_or_default()
    })
}

/// The season a pack is brought home for, and the series it's of: the episodes of it the pack
/// was taken for, or every episode of it from a pack of several seasons.
struct Taken {
    wanted: crate::search::Wanted,
    /// The series' episodes in the order it follows, for names numbered from the first.
    order: Vec<(i64, i64)>,
    season: i64,
    /// None: any episode of the season (a pack of several seasons, recorded for this one).
    episodes: Option<Vec<i64>>,
    /// A pack of several seasons named by them ("S01+02", the complete series) rather than
    /// numbered from the first episode across them: its files may number each season from its
    /// own first episode.
    by_seasons: bool,
}

/// What a season pack taken in part, or a pack of several seasons, is brought home for; None
/// for any other download, all of whose files are brought home. A pack of several seasons
/// ("S01-S03", the complete series, or episodes numbered from the first across seasons) is
/// recorded for the season it was searched for, and only that season's files come home (each
/// is checked against that season's runtimes); the rest stay on the seedbox.
async fn taken(pool: &SqlitePool, row: &Row) -> anyhow::Result<Result<Option<Taken>, Stop>> {
    let episodes: Option<Vec<i64>> = match row.episodes.as_deref() {
        Some(episodes) => Some(serde_json::from_str(episodes)?),
        None if row.wanted_series_id.is_some() => None,
        None => return Ok(Ok(None)),
    };
    let target = row.target();
    let wanted = match target {
        Some(target @ Target::Series { .. }) => crate::search::load_wanted(pool, target).await?,
        _ => None,
    };
    let order = match &wanted {
        Some(wanted) => crate::search::episode_order(pool, wanted).await?,
        None => Vec::new(),
    };
    let several = several_seasons(&order, &row.title);
    if episodes.is_none() && !several {
        return Ok(Ok(None));
    }
    let (Some(wanted), Some(Target::Series { season, .. })) = (wanted, target) else {
        return Ok(Err(Stop::Fail(
            "it was taken for part of a series that isn't wanted any more".into(),
        )));
    };
    Ok(Ok(Some(Taken {
        wanted,
        order,
        season,
        episodes,
        by_seasons: several
            && !matches!(
                crate::release::parse(&row.title).episodes,
                crate::release::Episodes::Absolute(_)
            ),
    })))
}

/// How each season's folder in a pack numbers its episodes ([`copies::numbering`]), by the
/// folders down to the one naming the season.
type Readings<'a> = BTreeMap<&'a [&'a str], Result<copies::Numbering, copies::Unclear>>;

impl Taken {
    /// Whether a file is never one of the season's episodes: an extra, anything in an extras or
    /// specials folder whatever its name, or a film.
    fn left_out(&self, parts: &[&str]) -> bool {
        let Some((name, folders)) = parts.split_last() else {
            return true;
        };
        is_extra(parts)
            || in_extras_folder(folders)
            || (self.season > 0 && copies::in_specials_folder(folders))
            || a_film(name, &self.wanted.titles)
    }

    /// How each season's folder numbers its episodes, from every number its videos carry; and
    /// why, for each folder of the season taken whose numbering can't be told.
    fn readings<'a>(
        &self,
        paths: &'a [(&TorrentFile, Vec<&'a str>)],
    ) -> (Readings<'a>, Vec<String>) {
        let mut numbers: BTreeMap<&[&str], (i64, Vec<i64>)> = BTreeMap::new();
        for (file, parts) in paths {
            let Some((name, folders)) = parts.split_last() else {
                continue;
            };
            if !has_extension(&file.path, VIDEO) || self.left_out(parts) {
                continue;
            }
            if let copies::SeasonFolder::Named { season, depth } = copies::season_folder(folders)
                && let crate::release::Episodes::Absolute(found) =
                    crate::release::parse(name).episodes
            {
                let (_, all) = numbers
                    .entry(&folders[..depth])
                    .or_insert((season, Vec::new()));
                all.extend(found);
            }
        }
        let mut unclear = Vec::new();
        let readings = numbers
            .into_iter()
            .map(|(folder, (season, all))| {
                let reading = copies::numbering(&self.order, season, &all);
                if let Err(why) = reading
                    && season == self.season
                {
                    let folder = folder.join("/");
                    unclear.push(match why {
                        copies::Unclear::Both => format!(
                            "the numbers in its folder {folder} could be season {season}'s own \
                             or counted from the series' first episode"
                        ),
                        copies::Unclear::Neither => format!(
                            "the numbers in its folder {folder} are neither season {season}'s \
                             own nor counted from the series' first episode"
                        ),
                    });
                }
                (folder, reading)
            })
            .collect();
        (readings, unclear)
    }

    /// The season and episodes a file is, when it's one of the episodes taken, for certain: its
    /// own name gives them (or numbers from the first episode that map to them), every one of
    /// them taken (any, from a pack of several seasons). A season its folders name ("Season 2",
    /// "Show S02") is the file's: a number in its name is read as its folder's numbering is
    /// ([`Self::readings`]), and a name giving another season, folders giving two, or a folder
    /// whose numbering can't be told leave it behind, as does anything
    /// [left out](Self::left_out). With it, whether it was read from a number counted from the
    /// series' first episode in no season's folder.
    fn holds(&self, parts: &[&str], readings: &Readings) -> Option<(copies::Episode, bool)> {
        use crate::release::Episodes;
        let (name, folders) = parts.split_last()?;
        if self.left_out(parts) {
            return None;
        }
        let named = match (crate::release::parse(name).episodes, folders.last()) {
            // "Subs/Show.S01E01.1080p-GRP/2_English.srt" is that episode's.
            (Episodes::None, Some(folder)) if has_extension(name, SUBTITLES) => {
                match crate::release::parse(folder).episodes {
                    named @ Episodes::Standard { .. } => named,
                    _ => Episodes::None,
                }
            }
            (named, _) => named,
        };
        let (named, from_first) = match (copies::season_folder(folders), named) {
            (copies::SeasonFolder::Unnamed, named) => {
                let from_first = matches!(named, Episodes::Absolute(_));
                (named, from_first)
            }
            (copies::SeasonFolder::Named { season, depth }, Episodes::Absolute(numbers)) => {
                let episodes = match readings.get(&folders[..depth]) {
                    Some(Ok(copies::Numbering::InSeason)) => numbers,
                    Some(Ok(copies::Numbering::FromFirst)) => {
                        copies::from_first(&self.order, season, &numbers)?
                    }
                    _ => return None,
                };
                (Episodes::Standard { season, episodes }, false)
            }
            (
                copies::SeasonFolder::Named { season, .. },
                named @ Episodes::Standard { season: own, .. },
            ) if own == season => (named, false),
            _ => return None,
        };
        match crate::search::in_order(&self.order, &named) {
            Ok(Episodes::Standard { season, episodes })
                if season == self.season
                    && !episodes.is_empty()
                    && self
                        .episodes
                        .as_ref()
                        .is_none_or(|taken| episodes.iter().all(|e| taken.contains(e))) =>
            {
                Some(((season, episodes), from_first))
            }
            _ => None,
        }
    }

    /// Which of a download's files (by their place in `paths`) come home: those it
    /// [holds](Self::holds), one copy of each episode ([`copies::one_each`]). In a pack named by
    /// its seasons, two videos numbered from the first episode as the same one, in no season's
    /// folder, may be two seasons' episodes numbered alike rather than two copies: then nothing
    /// numbered so comes home. With them, why folders of the season taken stay behind.
    fn kept(&self, paths: &[(&TorrentFile, Vec<&str>)]) -> (HashSet<usize>, Vec<String>) {
        let (readings, unclear) = self.readings(paths);
        let held: Vec<(usize, copies::Episode, bool)> = paths
            .iter()
            .enumerate()
            .filter_map(|(i, (_, parts))| {
                let (episode, from_first) = self.holds(parts, &readings)?;
                Some((i, episode, from_first))
            })
            .collect();
        let mut seen = HashSet::new();
        let alike = self.by_seasons
            && held
                .iter()
                .filter(|(i, _, from_first)| *from_first && has_extension(&paths[*i].0.path, VIDEO))
                .any(|(_, episode, _)| !seen.insert(episode));
        let held = held
            .into_iter()
            .filter(|(_, _, from_first)| !(alike && *from_first))
            .map(|(i, episode, _)| (i, episode))
            .collect();
        (copies::one_each(paths, held), unclear)
    }
}

/// Whether a file's name, before its episode numbers, says it's a film ("Show the Movie 2 -
/// 03", "Show Movie 1") where the series' own name doesn't: a series pack's films ("Complete
/// Series + Movies") stay behind, whatever number their names carry, so none is taken for an
/// episode.
fn a_film(name: &str, series: &[String]) -> bool {
    let film_word = |word: &str| matches!(word, "movie" | "movies" | "film");
    let in_series = series
        .iter()
        .any(|t| crate::search::comparable(t).split(' ').any(film_word));
    let title = crate::release::parse(name).title;
    !in_series && crate::search::comparable(&title).split(' ').any(film_word)
}

/// Whether a release's name says it holds several seasons ("S01-S03", "Complete Series"), or
/// numbers episodes from the first across several, as `order`, the order its series follows,
/// maps them ("0001-1071"). A batch within one season isn't.
fn several_seasons(order: &[(i64, i64)], title: &str) -> bool {
    use crate::release::Episodes;
    match crate::release::parse(title).episodes {
        Episodes::Seasons(seasons) => seasons.len() > 1,
        Episodes::CompleteSeries => true,
        numbered @ Episodes::Absolute(_) => matches!(
            crate::search::in_order(order, &numbered),
            Ok(Episodes::Seasons(seasons)) if seasons.len() > 1
        ),
        _ => false,
    }
}

/// A movie's largest video, which is the film whatever its name says ("Trailer Park…").
fn film<'a>(row: &Row, paths: &[(&'a TorrentFile, Vec<&str>)]) -> Option<&'a str> {
    row.wanted_movie_id?;
    paths
        .iter()
        .filter(|(file, _)| has_extension(&file.path, VIDEO))
        .max_by_key(|(file, _)| file.size)
        .map(|(file, _)| file.path.as_str())
}

/// Why a plan has nothing to import: no audio for an album, no video, only extras, or none of
/// the episodes a season pack was taken for.
fn nothing_to_import(
    row: &Row,
    planned: &[Planned],
    album: bool,
    only: Option<&Taken>,
    unclear: &[String],
) -> Option<Stop> {
    if let Some(only) = only
        && !planned.iter().any(|p| has_extension(&p.name, VIDEO))
    {
        let why = match &only.episodes {
            Some(episodes) => format!(
                "none of its files can be told to be one of the episodes it was taken for ({} of \
                 season {})",
                crate::rss::numbers(episodes),
                only.season
            ),
            None => format!(
                "it holds several seasons, and none of its files can be told to be an episode of \
                 season {}, the one it was taken for",
                only.season
            ),
        };
        return Some(Stop::Fail(match unclear {
            [] => why,
            unclear => format!("{why}: {}", unclear.join("; ")),
        }));
    }
    let (needed, kind) = if album {
        (AUDIO_EXTENSIONS, "audio")
    } else {
        (VIDEO, "video")
    };
    if !planned.iter().any(|p| has_extension(&p.name, needed)) {
        return Some(Stop::Fail(format!(
            "{} has no {kind} files to import",
            row.title
        )));
    }
    let own_video = |p: &Planned| has_extension(&p.name, VIDEO) && p.folder != EXTRAS;
    (!album && !planned.iter().any(own_video)).then(|| {
        Stop::Fail(format!(
            "{} holds only extras (creditless songs, trailers and the like), none of the title's own videos",
            row.title
        ))
    })
}

pub(crate) fn has_extension(name: &str, extensions: &[&str]) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| extensions.contains(&e.to_ascii_lowercase().as_str()))
}

/// An album's track: an audio file, not one in a sample folder, nor a Mac's hidden copy of one
/// ("._01.flac", or anything in __MACOSX).
pub(super) fn is_track(parts: &[&str]) -> bool {
    let name = parts.last().copied().unwrap_or_default();
    let skipped = parts.iter().any(|p| {
        p.starts_with('.')
            || ["sample", "samples", "__macosx"].contains(&p.to_ascii_lowercase().as_str())
    });
    has_extension(name, AUDIO_EXTENSIONS) && !skipped
}

/// An album's cover image, named as a library scan looks for one ("cover.jpg", "folder.png"…).
pub(crate) fn is_cover(name: &str) -> bool {
    let stem = Path::new(name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    COVER_NAMES.contains(&stem.as_str()) && has_extension(name, IMAGE_EXTENSIONS)
}

#[cfg(test)]
mod film_tests {
    use super::a_film;

    #[test]
    fn a_series_packs_films_are_told_from_its_episodes() {
        let series = ["Some Anime".to_owned()];
        for film in [
            "Some Anime the Movie 1 - The Lost Island [1080p].mkv",
            "[Group] Some Anime Movie - 02 [BD 1080p].mkv",
            "Some.Anime.Movies.S01E03.1080p.mkv",
            "Some Anime Film 3.mkv",
        ] {
            assert!(a_film(film, &series), "{film}");
        }
        for episode in [
            "[Group] Some Anime - 121 [BD 1080p].mkv",
            "Some.Anime.S03E05.Moving.On.1080p.mkv",
        ] {
            assert!(!a_film(episode, &series), "{episode}");
        }
        // A series named for films keeps its episodes.
        let named = ["The Movie Show".to_owned()];
        assert!(!a_film("The.Movie.Show.S01E01.1080p.mkv", &named));
    }
}
