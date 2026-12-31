//! Whether a downloaded book's files are the wanted book, by what they say about themselves:
//! an EPUB's title, authors, ISBN and language, a PDF's document title and author, an
//! audiobook's tags. An ISBN of the wanted book's fits whatever else it says. Otherwise the
//! title must be the book's (a subtitle after a colon or a dash may follow) and every word of
//! the author's name must be in one of its authors; a language other than the one asked for
//! doesn't fit. A file that says neither its title nor its author doesn't fit either.

use std::path::{Path, PathBuf};

use super::WantedBook;
use crate::book_release::title_words;
use crate::search::comparable;

/// What a file says about itself.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Says {
    pub(crate) title: Option<String>,
    pub(crate) authors: Vec<String>,
    pub(crate) isbn: Option<String>,
    pub(crate) language: Option<String>,
}

/// Why the copies `files` (each a part file and its name in the library, whose extension
/// says its kind) aren't the wanted book, or None when they are.
pub(crate) async fn misfit(wanted: &WantedBook, files: &[(PathBuf, String)]) -> Option<String> {
    let Some((first, name)) = files.first() else {
        return Some("it has no file to check".into());
    };
    for (path, name) in files {
        if let Some(why) = crate::transfer::contents::not_a_book(name, path).await {
            return Some(why);
        }
    }
    let says = match read(first, name).await {
        Ok(says) => says,
        Err(why) => return Some(why),
    };
    why_not(wanted, &says)
}

/// What the file at `path` says, by its kind: the extension of `name`, as a part file's own
/// name ends in ".melete-part".
async fn read(path: &Path, name: &str) -> Result<Says, String> {
    let extension = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_lowercase();
    let path = path.to_path_buf();
    match extension.as_str() {
        "epub" => tokio::task::spawn_blocking(move || crate::books::epub::read(&path))
            .await
            .map_err(|err| err.to_string())?
            .map(|epub| Says {
                title: epub.title,
                authors: epub
                    .creators
                    .into_iter()
                    .filter(|(role, _)| *role == crate::books::Role::Author)
                    .map(|(_, name)| name)
                    .collect(),
                isbn: epub.isbn,
                language: epub.language,
            })
            .map_err(|err| format!("its EPUB can't be read: {err:#}")),
        "pdf" => {
            let Some(renderer) = crate::books::pdf::renderer() else {
                return Err("nothing here reads PDFs".into());
            };
            let bytes = tokio::fs::read(&path)
                .await
                .map_err(|err| format!("its PDF can't be read: {err}"))?;
            let renderer = renderer.clone();
            let info =
                tokio::task::spawn_blocking(move || crate::books::pdf::info(&renderer, bytes))
                    .await
                    .map_err(|err| err.to_string())?
                    .map_err(|err| format!("its PDF can't be read: {err:#}"))?;
            Ok(Says {
                title: info.0,
                authors: info.1.into_iter().collect(),
                ..Says::default()
            })
        }
        _ => {
            let ffprobe = crate::library::books::audio::ffprobe();
            let (_, tags) = crate::probe::audiobook(&ffprobe, &path, Path::new(name))
                .await
                .map_err(|err| format!("its tags can't be read: {err}"))?;
            let tag = |names: &[&str]| names.iter().find_map(|n| tags.get(*n)).cloned();
            Ok(Says {
                title: tag(&["album", "title"]),
                authors: tag(&["album_artist", "artist"]).into_iter().collect(),
                language: tag(&["language"]),
                ..Says::default()
            })
        }
    }
}

/// Why what a file says isn't the wanted book, or None when it is.
pub(crate) fn why_not(wanted: &WantedBook, says: &Says) -> Option<String> {
    let isbn = says.isbn.as_deref().and_then(crate::books::naming::isbn13);
    if isbn.is_some_and(|isbn| wanted.isbns.contains(&isbn)) {
        return None;
    }
    if let (Some(want), Some(said)) = (wanted.language.as_deref(), says.language.as_deref()) {
        let base = |code: &str| crate::languages::Language::parse(code).map(|l| l.base);
        if base(want).is_some() && base(said).is_some() && base(want) != base(said) {
            return Some(format!("it says it's in another language ({said})"));
        }
    }
    let said_title = says.title.as_deref().filter(|t| !t.trim().is_empty());
    if said_title.is_none() && says.authors.is_empty() {
        return Some("it says nothing about itself: no title, no author".into());
    }
    let title_fits = said_title.is_some_and(|t| same_title(t, &wanted.title));
    let author_words: Vec<String> = comparable(&wanted.author)
        .split(' ')
        .map(str::to_owned)
        .collect();
    let author_fits = says.authors.iter().any(|name| {
        let name = comparable(name);
        let words: Vec<&str> = name.split(' ').collect();
        author_words.iter().all(|w| words.contains(&w.as_str()))
    });
    if title_fits && author_fits {
        return None;
    }
    Some(format!(
        "it says it's {} by {}",
        said_title.map_or_else(|| "untitled".to_owned(), |t| format!("\"{t}\"")),
        if says.authors.is_empty() {
            "no one".to_owned()
        } else {
            says.authors.join(", ")
        }
    ))
}

/// Whether `said` is the title `wanted`, a subtitle after a colon or a dash allowed.
fn same_title(said: &str, wanted: &str) -> bool {
    let main = said
        .split([':', '—', '–'])
        .next()
        .unwrap_or(said)
        .split(" - ")
        .next()
        .unwrap_or(said);
    // "Volume 5" and "Vol. 5 (light novel)" are the same volume.
    let wanted = title_words(wanted);
    title_words(said) == wanted || title_words(main) == wanted
}
