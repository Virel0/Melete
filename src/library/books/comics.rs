//! Reading a comic: a CBZ's or a folder's pages in order, with their sizes when known, and
//! its ComicInfo.xml.

use super::*;

/// What a comic's ComicInfo says, with its pages in order.
fn from_comicinfo(info: Option<ComicInfo>, images: Vec<String>) -> Read {
    let info = info.unwrap_or_default();
    let chapters = chapters(&images);
    let mut pages: Vec<Page> = images
        .into_iter()
        .zip(chapters)
        .map(|(name, chapter)| Page {
            double: false,
            kind: None,
            name,
            chapter,
        })
        .collect();
    for described in &info.pages {
        if let Some(page) = pages.get_mut(described.image) {
            page.kind.clone_from(&described.kind);
            page.double = described.double;
        }
    }
    let cover = pages
        .iter()
        .find(|p| p.kind.as_deref() == Some("FrontCover"))
        .or_else(|| pages.first())
        .map(|p| p.name.clone());
    Read {
        title: info.title.unwrap_or_default(),
        credits: info.creators,
        series: info.series,
        number: info.number.or(info.volume),
        language: info.language,
        isbn: info.isbn,
        publisher: info.publisher,
        published: info.year.map(|y| y.to_string()),
        description: info.summary,
        subjects: info.genres,
        direction: info.direction,
        age_rating: info.age_rating,
        pages: Some(pages),
        cover,
        ..Read::default()
    }
}

/// Each page's chapter: the folder it's in when the pages are in several, else the chapter its
/// name gives (`c012`, `ch.12`, `chapter 12`), else none.
pub(super) fn chapters(names: &[String]) -> Vec<Option<String>> {
    static CHAPTER: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)(?:^|[^a-z])c(?:h(?:apter)?)?[\s._-]*(\d+(?:\.\d+)?)")
            .expect("valid")
    });
    let folder = |name: &str| name.rsplit_once('/').map(|(f, _)| f.to_owned());
    let mut folders: Vec<Option<String>> = names.iter().map(|n| folder(n)).collect();
    folders.dedup();
    if folders.len() > 1 {
        return names
            .iter()
            .map(|n| folder(n).map(|f| f.rsplit('/').next().unwrap_or(&f).to_owned()))
            .collect();
    }
    names
        .iter()
        .map(|n| {
            let file = n.rsplit('/').next().unwrap_or(n);
            CHAPTER
                .captures(file)
                .and_then(|c| Number::parse(&c[1]))
                .map(|n| n.text)
        })
        .collect()
}

/// Whether `name` (a path in an archive or folder) is a page: an image, not hidden, not in a
/// macOS resource folder.
fn is_page(name: &str) -> bool {
    has_extension(name, PAGE_EXTENSIONS)
        && !name
            .split('/')
            .any(|part| part.starts_with('.') || part == "__MACOSX")
}

/// Reads a CBZ: its images in order and its ComicInfo.xml.
pub(super) fn comic_archive(path: &Path) -> anyhow::Result<Read> {
    let mut archive = Archive::open(path)?;
    let mut images: Vec<String> = archive
        .names()
        .filter(|n| is_page(n))
        .map(str::to_owned)
        .collect();
    images.sort_by(|a, b| naming::natural(a, b));
    let info_name = archive
        .names()
        .filter(|n| {
            n.rsplit('/')
                .next()
                .is_some_and(|f| f.eq_ignore_ascii_case("ComicInfo.xml"))
        })
        .min_by_key(|n| n.matches('/').count())
        .map(str::to_owned);
    let info = match info_name {
        Some(name) => {
            let bytes = archive.read(&name, comicinfo::MOST_BYTES)?;
            Some(comicinfo::parse(&crate::books::xml::text(&bytes)).context("its ComicInfo.xml")?)
        }
        None => None,
    };
    if images.is_empty() {
        anyhow::bail!("the archive holds no images");
    }
    Ok(from_comicinfo(info, images))
}

/// Reads a folder of images: its images in order and its ComicInfo.xml.
pub(super) fn comic_folder(path: &Path) -> anyhow::Result<Read> {
    let mut images = Vec::new();
    let mut info = None;
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        // Links are left alone: a page is only ever a file in the folder itself.
        if !entry.file_type()?.is_file() {
            continue;
        }
        if name.eq_ignore_ascii_case("ComicInfo.xml") {
            if entry.metadata()?.len() > comicinfo::MOST_BYTES {
                anyhow::bail!("its ComicInfo.xml is too large to read");
            }
            let bytes = std::fs::read(entry.path())?;
            info = Some(
                comicinfo::parse(&crate::books::xml::text(&bytes)).context("its ComicInfo.xml")?,
            );
        } else if is_page(&name) {
            images.push(name);
        }
    }
    images.sort_by(|a, b| naming::natural(a, b));
    Ok(from_comicinfo(info, images))
}
