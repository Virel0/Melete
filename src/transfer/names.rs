//! What a download's files are called in the library: as the release names them, except where that
//! name would lose what they are. A subtitle in a folder named after its episode takes the
//! episode's name; a lone episode whose own name says nothing takes the release's.

use super::*;

/// The videos of a download, for telling its samples and whose its subtitles are.
pub(super) struct Naming<'a> {
    /// The release's name, in lower case.
    release: String,
    /// The largest video's size.
    largest: i64,
    /// Whether it's of a series, whose episodes may have the word "sample" in their titles.
    series: bool,
    /// Each video's name without its extension.
    videos: Vec<&'a str>,
    /// What the only video is called instead, without its extension: it's an episode, and its own
    /// name doesn't say which.
    instead: Option<String>,
}

impl<'a> Naming<'a> {
    pub(super) fn of(row: &Row, paths: &[(&'a TorrentFile, Vec<&'a str>)]) -> Self {
        let mut naming = Naming {
            release: row.title.to_ascii_lowercase(),
            largest: paths
                .iter()
                .filter(|(file, _)| has_extension(&file.path, VIDEO))
                .map(|(file, _)| file.size)
                .max()
                .unwrap_or_default(),
            series: row.wanted_series_id.is_some(),
            videos: Vec::new(),
            instead: None,
        };
        naming.videos = paths
            .iter()
            .filter(|(file, parts)| has_extension(&file.path, VIDEO) && naming.wants(file, parts))
            .filter(|(_, parts)| !is_extra(parts))
            .filter_map(|(_, parts)| stem(parts.last()?))
            .collect();
        naming.instead = match naming.videos.as_slice() {
            [only] if row.wanted_series_id.is_some() => release_name(&row.title, only),
            _ => None,
        };
        naming
    }

    /// Whether a file is a video or subtitles to bring home: not a sample, what's in a Sample or
    /// Screens folder, nor a Mac's hidden copy ("._Film.mkv", or anything in __MACOSX).
    pub(super) fn wants(&self, file: &TorrentFile, parts: &[&str]) -> bool {
        let Some((name, folders)) = parts.split_last() else {
            return false;
        };
        let skipped = |folder: &&str| {
            ["sample", "samples", "screens", "__macosx"]
                .contains(&folder.to_ascii_lowercase().as_str())
        };
        (has_extension(name, VIDEO) || has_extension(name, SUBTITLES))
            && !name.starts_with("._")
            && !folders.iter().any(skipped)
            && !self.sample(name, file.size)
    }

    /// Whether a file's name says it's a sample. Where the release's own name has the word ("Free
    /// Samples"), so does its film: there a sample says it once more, or is a small part of the
    /// largest video's size. An episode as large as others isn't one, whatever its title.
    fn sample(&self, name: &str, size: i64) -> bool {
        use crate::release::{Episodes, parse};
        if self.series
            && size >= self.largest / 4
            && has_extension(name, VIDEO)
            && matches!(parse(name).episodes, Episodes::Standard { .. })
        {
            return false;
        }
        let said = name.to_ascii_lowercase().matches("sample").count();
        let of_title = self.release.matches("sample").count();
        said > of_title || (said > 0 && has_extension(name, VIDEO) && size < self.largest / 10)
    }

    /// A file's name in the library.
    pub(super) fn name(&self, parts: &[&str]) -> String {
        let Some((name, folders)) = parts.split_last() else {
            return String::new();
        };
        if has_extension(name, SUBTITLES)
            && let Some(video) = folders.last().and_then(|folder| self.video_named(folder))
        {
            return subtitle_name(video, self.instead.as_deref().unwrap_or(video), name);
        }
        match (&self.instead, self.videos.as_slice()) {
            (Some(instead), [only]) => match name.strip_prefix(only) {
                Some(rest) if rest.starts_with('.') => format!("{instead}{rest}"),
                _ => (*name).to_owned(),
            },
            _ => (*name).to_owned(),
        }
    }

    /// The video a folder is named after ("Subs/Show.S01E01.1080p-GRP/2_English.srt").
    fn video_named(&self, folder: &str) -> Option<&'a str> {
        let mut named = self
            .videos
            .iter()
            .filter(|video| video.eq_ignore_ascii_case(folder));
        let video = named.next()?;
        named.next().is_none().then_some(video)
    }
}

fn stem(name: &str) -> Option<&str> {
    name.rsplit_once('.').map(|(stem, _)| stem)
}

/// What the release calls the one episode it holds, when the file's own name says no episode
/// ("a8f7d9e0.mkv") and the release's does; None when it's fine as it is.
fn release_name(release: &str, video: &str) -> Option<String> {
    use crate::release::{Episodes, parse};
    if parse(video).episodes != Episodes::None {
        return None;
    }
    let release = match release.rsplit_once('.') {
        Some((name, _)) if has_extension(release, VIDEO) => name,
        _ => release,
    };
    let name = folder_name(release, None);
    matches!(parse(&name).episodes, Episodes::Standard { .. }).then_some(name)
}

/// A subtitle's name beside its `video`, brought home as `called`, with the language and flags its
/// own name gives: "2_English" becomes "Show.S01E01.1080p-GRP.2.English", and as Melete reads tags
/// by code, ".en" too. One named after its video already keeps its tags as they are.
fn subtitle_name(video: &str, called: &str, name: &str) -> String {
    let after = name
        .get(..video.len())
        .filter(|start| start.eq_ignore_ascii_case(video))
        .map(|_| &name[video.len()..]);
    if let Some(tags) = after.filter(|tags| tags.starts_with('.')) {
        return format!("{called}{tags}");
    }
    let (own, extension) = name.rsplit_once('.').unwrap_or((name, "srt"));
    let own = after.map_or(own, |_| &own[video.len()..]);
    let words: Vec<&str> = own
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let code = words.iter().find_map(|word| {
        let word = word.to_ascii_lowercase();
        let known = LANGUAGES.iter().find(|(named, _)| *named == word);
        known.map(|(_, code)| (*code).to_owned())
    });
    let mut parts = vec![called.to_owned()];
    parts.extend(words.iter().map(|w| (*w).to_owned()));
    parts.extend(code);
    parts.push(extension.to_owned());
    parts.join(".")
}

/// Languages as releases write them out in subtitles' names, and their codes.
const LANGUAGES: [(&str, &str); 28] = [
    ("arabic", "ar"),
    ("bulgarian", "bg"),
    ("chinese", "zh"),
    ("croatian", "hr"),
    ("czech", "cs"),
    ("danish", "da"),
    ("dutch", "nl"),
    ("english", "en"),
    ("finnish", "fi"),
    ("french", "fr"),
    ("german", "de"),
    ("greek", "el"),
    ("hebrew", "he"),
    ("hindi", "hi"),
    ("hungarian", "hu"),
    ("indonesian", "id"),
    ("italian", "it"),
    ("japanese", "ja"),
    ("korean", "ko"),
    ("norwegian", "no"),
    ("polish", "pl"),
    ("portuguese", "pt"),
    ("romanian", "ro"),
    ("russian", "ru"),
    ("spanish", "es"),
    ("swedish", "sv"),
    ("thai", "th"),
    ("turkish", "tr"),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn row(title: &str, series: bool) -> Row {
        Row {
            title: title.into(),
            wanted_movie_id: (!series).then_some(1),
            wanted_series_id: series.then_some(1),
            season: series.then_some(1),
            episode: None,
            wanted_album_id: None,
            save_path: None,
            files: None,
            attempts: 0,
            episodes: None,
        }
    }

    /// Each file of a release brought home, by the name it gets.
    fn named(title: &str, series: bool, files: &[(&str, i64)]) -> Vec<String> {
        let files: Vec<TorrentFile> = files
            .iter()
            .map(|(path, size)| TorrentFile {
                path: (*path).into(),
                size: *size,
            })
            .collect();
        let paths: Vec<_> = files
            .iter()
            .map(|f| (f, f.path.split('/').collect::<Vec<_>>()))
            .collect();
        let naming = Naming::of(&row(title, series), &paths);
        paths
            .iter()
            .filter(|(file, parts)| naming.wants(file, parts))
            .map(|(_, parts)| naming.name(parts))
            .collect()
    }

    #[test]
    fn subtitles_in_a_folder_per_episode_take_the_episodes_name() {
        let title = "Show.S01.1080p.WEB.H264-GRP";
        assert_eq!(
            named(
                title,
                true,
                &[
                    ("P/Show.S01E01.1080p-GRP.mkv", 900),
                    ("P/Show.S01E02.1080p-GRP.mkv", 900),
                    ("P/Subs/Show.S01E01.1080p-GRP/2_English.srt", 1),
                    ("P/Subs/Show.S01E02.1080p-GRP/2_English.srt", 1),
                    ("P/Subs/Show.S01E02.1080p-GRP/3_English.forced.srt", 1),
                    ("P/Subs/show.s01e02.1080p-grp/Show.S01E02.1080p-GRP.srt", 1),
                    (
                        "P/Subs/Show.S01E02.1080p-GRP/Show.S01E02.1080p-GRP.fr.srt",
                        1
                    ),
                    (
                        "P/Subs/Show.S01E01.1080p-GRP/Show.S01E01.1080p-GRP.pt-BR.srt",
                        1
                    ),
                    ("P/Other/2_English.srt", 1),
                ],
            ),
            [
                "Show.S01E01.1080p-GRP.mkv",
                "Show.S01E02.1080p-GRP.mkv",
                "Show.S01E01.1080p-GRP.2.English.en.srt",
                "Show.S01E02.1080p-GRP.2.English.en.srt",
                "Show.S01E02.1080p-GRP.3.English.forced.en.srt",
                "Show.S01E02.1080p-GRP.srt",
                "Show.S01E02.1080p-GRP.fr.srt",
                "Show.S01E01.1080p-GRP.pt-BR.srt",
                "2_English.srt",
            ]
        );
    }

    #[test]
    fn a_lone_episode_that_says_nothing_takes_the_releases_name() {
        let title = "Show.S01E05.1080p.WEB.H264-GRP";
        assert_eq!(
            named(
                title,
                true,
                &[("x/a8f7d9e0.mkv", 900), ("x/a8f7d9e0.en.srt", 1)]
            ),
            [
                "Show.S01E05.1080p.WEB.H264-GRP.mkv",
                "Show.S01E05.1080p.WEB.H264-GRP.en.srt"
            ]
        );
        // One that says which it is keeps its name, as do a film and a pack's files.
        let own = "Show.105.mkv";
        for (title, series, files) in [
            (title, true, vec![("Show - S01E05.mkv", 900)]),
            (title, true, vec![(own, 900), ("b.mkv", 900)]),
            ("Film.2020.1080p-GRP", false, vec![("a8f7d9e0.mkv", 900)]),
            ("Show.S01.1080p-GRP", true, vec![("a8f7d9e0.mkv", 900)]),
        ] {
            let kept: Vec<&str> = files.iter().map(|f| f.0).collect();
            assert_eq!(named(title, series, &files), kept, "{title}");
        }
    }

    #[test]
    fn a_film_about_samples_isnt_a_sample() {
        let title = "Free.Samples.2012.1080p.BluRay.x264-GRP";
        assert_eq!(
            named(
                title,
                false,
                &[
                    ("f/free.samples.2012.1080p.bluray.x264-grp.mkv", 9000),
                    ("f/free.samples.2012.1080p.bluray.x264-grp.sample.mkv", 1000),
                    ("f/grp-sample.mkv", 100),
                    ("f/Sample/a.mkv", 1000),
                    ("f/free.samples.2012.1080p.bluray.x264-grp.en.srt", 1),
                    ("f/._free.samples.2012.1080p.bluray.x264-grp.mkv", 1),
                    ("__MACOSX/f/._x.mkv", 1),
                    ("__MACOSX/f/x.mkv", 1),
                ],
            ),
            [
                "free.samples.2012.1080p.bluray.x264-grp.mkv",
                "free.samples.2012.1080p.bluray.x264-grp.en.srt"
            ]
        );
        let pack = [
            ("Show.S02E04.1080p.mkv", 1000),
            ("Show.S02E05.The.Free.Sample.1080p.mkv", 900),
            ("show.s02e05.1080p-grp.sample.mkv", 60),
        ];
        let kept = [pack[0].0, pack[1].0];
        assert_eq!(named("Show.S02.1080p-GRP", true, &pack), kept);
        let other = "Film.2020.1080p-GRP";
        let files = [("Film.2020.mkv", 900), ("film-sample.mkv", 800)];
        assert_eq!(named(other, false, &files), ["Film.2020.mkv"]);
    }
}
