//! Whether a downloaded comic volume is the one wanted, by what it says about itself. An archive's
//! ComicInfo.xml, when it names its series, must name the wanted series (colour words left out
//! on both sides) and, when it gives a number, the volume's; its language must be the one asked
//! for, and a manga wanted in colour mustn't say it's black and white (nor one wanted in black
//! and white say it's in colour). Without a ComicInfo that names the series (a PDF,
//! which is only looked at for being one, a CBR that can't be unpacked, or an archive without one), the file's own name and folder must name
//! the series, as the library reads names.

use std::path::Path;

use crate::book_release::{Wanted, not_the_series};
use crate::books::comicinfo::{self, ComicInfo};
use crate::books::naming;
use crate::books::unpacked;

/// Why the volume or chapter `number` copied to `path` (named `name` in the library; `rel` is where it
/// was in the release) isn't the wanted one, or None when it is.
pub(crate) async fn misfit(
    wanted: &Wanted,
    number: f64,
    path: &Path,
    name: &str,
    rel: &str,
) -> Option<String> {
    if let Some(why) = crate::transfer::contents::not_a_book(name, path).await {
        return Some(why);
    }
    let info = if name.to_lowercase().ends_with(".cbz") {
        let path = path.to_path_buf();
        match tokio::task::spawn_blocking(move || comicinfo_of(&path)).await {
            Ok(Ok(info)) => info,
            Ok(Err(err)) => return Some(format!("its CBZ can't be read: {err:#}")),
            Err(err) => return Some(err.to_string()),
        }
    } else if name.to_lowercase().ends_with(".cbr") || name.to_lowercase().ends_with(".cb7") {
        // One that can't be unpacked goes by its name, as it does where nothing unpacks it.
        let path = path.to_path_buf();
        let read = tokio::task::spawn_blocking(move || comicinfo_of(&path)).await;
        read.ok().and_then(Result::ok).flatten()
    } else {
        None
    };
    if !naming::comic(name, false).chapter {
        return why_not(wanted, number, info.as_ref(), rel);
    }
    // A chapter's volume says nothing of which chapter it is.
    let chapter = info.map(|info| ComicInfo {
        volume: None,
        ..info
    });
    why_not(wanted, number, chapter.as_ref(), rel)
}

/// A comic archive's ComicInfo.xml, the one nearest its top; None when it has none.
fn comicinfo_of(path: &Path) -> anyhow::Result<Option<ComicInfo>> {
    let mut archive = unpacked::open(path)?;
    let name = archive
        .names()
        .filter(|n| {
            n.rsplit('/')
                .next()
                .is_some_and(|f| f.eq_ignore_ascii_case("ComicInfo.xml"))
        })
        .min_by_key(|n| n.matches('/').count())
        .map(str::to_owned);
    let Some(name) = name else { return Ok(None) };
    let bytes = archive.read(&name, comicinfo::MOST_BYTES)?;
    Ok(Some(comicinfo::parse(&crate::books::xml::text(&bytes))?))
}

/// Why what a volume says isn't the wanted volume `number`, or None when it is.
pub(crate) fn why_not(
    wanted: &Wanted,
    number: f64,
    info: Option<&ComicInfo>,
    rel: &str,
) -> Option<String> {
    let Some(series) = info.and_then(|i| i.series.as_deref()) else {
        // Nothing inside says what it is: its own name and folder count.
        let named = naming::comic(rel, false).series.unwrap_or_default();
        return not_the_series(&named, &wanted.title)
            .map(|_| format!("neither it nor its name says it's {}", wanted.title));
    };
    let info = info?;
    if not_the_series(series, &wanted.title).is_some() {
        return Some(format!("it says it's {series}"));
    }
    // Its number or its volume: a manga's Number is often its chapter's.
    let said: Vec<&naming::Number> = [info.number.as_ref(), info.volume.as_ref()]
        .into_iter()
        .flatten()
        .collect();
    if let Some(first) = said.first()
        && !said.iter().any(|n| n.value == number)
    {
        return Some(format!("it says it's number {}", first.text));
    }
    if let (Some(want), Some(said)) = (wanted.language.as_deref(), info.language.as_deref()) {
        let base = |code: &str| crate::languages::Language::parse(code).map(|l| l.base);
        if base(want).is_some() && base(said).is_some() && base(want) != base(said) {
            return Some(format!("it says it's in another language ({said})"));
        }
    }
    match (wanted.colour.as_deref(), info.black_and_white) {
        (Some("colour"), Some(true)) => Some("it says it's in black and white".into()),
        (Some("black_and_white"), Some(false)) => Some("it says it's in colour".into()),
        _ => None,
    }
}
