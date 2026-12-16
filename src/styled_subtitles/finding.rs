//! Looking for one episode's styled subtitles at the feed: its releases named for the episode,
//! their files named for it, the subtitle tracks taken out of those in the languages people
//! chose (else English), tried in that order until one is a real styled script whose timing fits
//! the video; then its fonts, and it's kept.

use std::collections::HashSet;
use std::sync::Arc;

use reqwest::Url;

use super::ass;
use super::feed::{Feed, FontFile, TooLarge};
use super::fit::{self, Reference};
use super::keeping::{Kept, KeptFont, Saving};
use super::naming::{names_episode, searches};
use super::{Episode, Outcome, Tools};
use crate::languages::Language;

/// Releases asked about at most, of those a search finds for the episode.
const MAX_RELEASES: usize = 5;
/// Subtitle tracks downloaded at most for one episode.
const MAX_TRIES: usize = 4;
/// Fonts kept at most with a script.
pub const MAX_FONTS: usize = 40;
/// The most all of a script's fonts may weigh together.
const MAX_FONTS_TOTAL: u64 = 256 * 1024 * 1024;

/// A subtitle track worth trying.
struct Candidate {
    release: String,
    url: Url,
    language: Language,
    /// Its language's place in those wanted.
    rank: usize,
    hosts: Arc<HashSet<String>>,
    fonts: Vec<FontFile>,
}

/// Looks for `episode`'s styled subtitles at `feed`, checks them against `reference` and keeps
/// what fits.
pub async fn find(
    tools: &Tools,
    feed: &Feed,
    episode: &Episode,
    reference: &Reference,
    languages: &[Language],
) -> Outcome {
    let (candidates, trouble) = candidates(feed, episode, languages).await;
    if candidates.is_empty() {
        return match trouble {
            Some(why) => Outcome::Failed(why),
            None => Outcome::Refused(format!(
                "the feed has no styled subtitles named for this episode in {}",
                languages
                    .iter()
                    .map(Language::code)
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        };
    }
    let mut why = Vec::new();
    for candidate in candidates.iter().take(MAX_TRIES) {
        match fitted(feed, episode, reference, candidate).await {
            Ok((script, fit)) => {
                return kept(tools, feed, episode, reference, candidate, &script, &fit).await;
            }
            Err(said) => {
                if !why.contains(&said) {
                    why.push(said);
                }
            }
        }
    }
    Outcome::Refused(format!("nothing found fits: {}", why.join("; ")))
}

/// The subtitle tracks found for `episode`, best first: in a wanted language, by the
/// language's place, then the feed's order. Also why asking failed, when every question did.
async fn candidates(
    feed: &Feed,
    episode: &Episode,
    languages: &[Language],
) -> (Vec<Candidate>, Option<String>) {
    let (mut releases, mut failed) = (Vec::new(), None);
    for words in searches(episode) {
        match feed.search(&words).await {
            Ok(found) => {
                for release in found
                    .into_iter()
                    .filter(|r| names_episode(&r.title, episode))
                {
                    if !releases
                        .iter()
                        .any(|r: &super::feed::Release| r.id == release.id)
                    {
                        releases.push(release);
                    }
                }
            }
            Err(err) => failed = Some(format!("{err:#}")),
        }
        if releases.len() >= MAX_RELEASES {
            break;
        }
    }
    let mut found = Vec::new();
    for release in releases.iter().take(MAX_RELEASES) {
        let files = match feed.files(release.id).await {
            Ok(files) => files,
            Err(err) => {
                failed = Some(format!("{err:#}"));
                continue;
            }
        };
        let hosts = Arc::new(files.hosts);
        for file in files
            .files
            .into_iter()
            .filter(|f| names_episode(&f.name, episode))
        {
            for track in file.tracks {
                let Some(language) = Language::parse(&track.language) else {
                    continue;
                };
                let Some(rank) = languages.iter().position(|l| *l == language) else {
                    continue;
                };
                found.push(Candidate {
                    release: release.title.clone(),
                    url: track.url,
                    language,
                    rank,
                    hosts: hosts.clone(),
                    fonts: file.fonts.clone(),
                });
            }
        }
    }
    found.sort_by_key(|c| c.rank);
    // Nothing was found and a question failed: say so rather than that there's nothing.
    let trouble = if found.is_empty() { failed } else { None };
    (found, trouble)
}

/// `candidate`'s script, read and fitted to the video; why not.
async fn fitted(
    feed: &Feed,
    episode: &Episode,
    reference: &Reference,
    candidate: &Candidate,
) -> Result<(ass::Script, fit::Fit), String> {
    let bytes = feed
        .download(&candidate.url, &candidate.hosts, ass::MAX_SCRIPT)
        .await
        .map_err(|err| {
            if err.is::<TooLarge>() {
                "the subtitles are larger than allowed".to_owned()
            } else {
                format!("the subtitles couldn't be downloaded: {err:#}")
            }
        })?;
    let script = ass::read(&bytes)?;
    let fit = fit::fit(&script.spoken(), reference, episode.probe.duration_seconds)?;
    Ok((script, fit))
}

/// Keeps `script` moved as `fit` says, with the fonts `candidate`'s file carries.
async fn kept(
    tools: &Tools,
    feed: &Feed,
    episode: &Episode,
    reference: &Reference,
    candidate: &Candidate,
    script: &ass::Script,
    fit: &fit::Fit,
) -> Outcome {
    let shifted = script.shifted(|t| fit.offset_at(t));
    let failed =
        |err: anyhow::Error| Outcome::Failed(format!("the subtitles couldn't be kept: {err:#}"));
    let mut saving = match Saving::start(&tools.subtitles).await {
        Ok(saving) => saving,
        Err(err) => return failed(err),
    };
    let fonts = match fonts(feed, candidate, &mut saving).await {
        Ok(fonts) => fonts,
        Err(err) => return failed(err),
    };
    let kept = Kept {
        file_id: episode.file_id,
        size: episode.size,
        modified_at: episode.modified_at,
        language: candidate.language.code(),
        source: feed.host(),
        release: candidate.release.chars().take(500).collect(),
        fitted_by: reference.kind().to_owned(),
        pieces: fit.pieces.clone(),
        lines: i64::try_from(fit.lines).unwrap_or(i64::MAX),
        matched: i64::try_from(fit.matched).unwrap_or(i64::MAX),
        fonts,
        fetched_at: crate::db::unix_now(),
    };
    match saving
        .finish(&tools.pool, &tools.subtitles, &kept, &shifted)
        .await
    {
        Ok(()) => Outcome::Kept,
        Err(err) => failed(err),
    }
}

/// The fonts `candidate`'s file carries that really are fonts, each at most the size fonts
/// are offered at, [`MAX_FONTS`] of them and [`MAX_FONTS_TOTAL`] together at most. A font
/// that can't be fetched or isn't one is left out. Each is written to `saving` as it arrives.
async fn fonts(
    feed: &Feed,
    candidate: &Candidate,
    saving: &mut Saving,
) -> anyhow::Result<Vec<KeptFont>> {
    let most = usize::try_from(crate::subtitles::FONT_LIMIT).unwrap_or(usize::MAX);
    let (mut kept, mut total) = (Vec::new(), 0_u64);
    for font in candidate.fonts.iter().take(MAX_FONTS) {
        let Ok(got) = feed.download(&font.url, &candidate.hosts, most).await else {
            continue;
        };
        let Some(kind) = ass::font_type(&got) else {
            continue;
        };
        let size = u64::try_from(got.len()).unwrap_or(u64::MAX);
        if total + size > MAX_FONTS_TOTAL {
            break;
        }
        total += size;
        saving.font(&got).await?;
        kept.push(KeptFont {
            file_name: crate::subtitles::bare_name(
                &font.name,
                i64::try_from(kept.len()).unwrap_or(0),
            ),
            mime_type: kind.to_owned(),
            size,
        });
    }
    Ok(kept)
}
