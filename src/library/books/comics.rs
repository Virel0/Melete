//! Reading a comic: a CBZ's or a folder's pages in order, with their sizes when known, and
//! its ComicInfo.xml.

use super::*;

/// What a comic's ComicInfo says, with its pages in order.
fn from_comicinfo(info: Option<ComicInfo>, images: Vec<(String, Size)>) -> Read {
    let info = info.unwrap_or_default();
    let names: Vec<String> = images.iter().map(|(name, _)| name.clone()).collect();
    let chapters = chapters(&names);
    let mut pages: Vec<Page> = images
        .into_iter()
        .zip(chapters)
        .map(|((name, (width, height)), chapter)| Page {
            // A page wider than it's tall is a spread, whatever ComicInfo says.
            double: width > height,
            kind: None,
            name,
            chapter,
            width,
            height,
        })
        .collect();
    for described in &info.pages {
        if let Some(page) = pages.get_mut(described.image) {
            page.kind.clone_from(&described.kind);
            page.double |= described.double;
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
        number: info.number,
        volume: info.volume,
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

/// A page's width and height in pixels.
type Size = (u32, u32);

/// A page's size from the start of its image, when it says and isn't too large to draw.
fn size_of(name: &str, head: &[u8]) -> anyhow::Result<Option<Size>> {
    let Ok(size) = imagesize::blob_size(head) else {
        return Ok(None);
    };
    let (width, height) = (u32::try_from(size.width)?, u32::try_from(size.height)?);
    if width == 0 || height == 0 {
        anyhow::bail!("page {name} has no pixels");
    }
    if u64::from(width) * u64::from(height) > MOST_PIXELS {
        anyhow::bail!("page {name} is {width}×{height}, more pixels than a page is drawn with");
    }
    Ok(Some((width, height)))
}

/// Reads a CBZ, CBR or CB7: its images in order with their sizes, and its ComicInfo.xml.
pub(super) fn comic_archive(path: &Path) -> anyhow::Result<Read> {
    let mut archive = unpacked::open(path)?;
    let mut names: Vec<String> = archive
        .names()
        .filter(|n| is_page(n))
        .map(str::to_owned)
        .collect();
    names.sort_by(|a, b| naming::natural(a, b));
    let mut images = Vec::with_capacity(names.len());
    for name in names {
        let head = archive.read_start(&name, HEAD_BYTES)?;
        let size = match size_of(&name, &head)? {
            Some(size) => Some(size),
            None if head.len() as u64 == HEAD_BYTES => {
                size_of(&name, &archive.read(&name, MOST_PAGE_BYTES)?)?
            }
            None => None,
        };
        let size = size.with_context(|| format!("page {name} isn't an image Melete can read"))?;
        images.push((name, size));
    }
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

/// Reads a folder of images: its images in order with their sizes, and its ComicInfo.xml.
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
    let mut sized = Vec::with_capacity(images.len());
    for name in images {
        let file = std::fs::File::open(path.join(&name))?;
        let len = file.metadata()?.len();
        if len > MOST_PAGE_BYTES {
            anyhow::bail!("page {name} is {len} bytes, more than a page is read with");
        }
        let mut whole = Vec::new();
        file.take(HEAD_BYTES).read_to_end(&mut whole)?;
        let size = match size_of(&name, &whole)? {
            Some(size) => Some(size),
            None if len > HEAD_BYTES => size_of(&name, &std::fs::read(path.join(&name))?)?,
            None => None,
        };
        let size = size.with_context(|| format!("page {name} isn't an image Melete can read"))?;
        sized.push((name, size));
    }
    Ok(from_comicinfo(info, sized))
}

/// A PDF's pages, by their place (`0` for the first), with their sizes in points, from the
/// process that reads PDFs at `renderer`; the first page is its cover. An encrypted PDF is
/// noted as copy protected and not read. None when reading it failed this once (its time ran
/// out, say), so the next scan reads it again rather than noting it can't be read.
pub(super) fn pdf(renderer: &Path, path: &Path) -> Option<Read> {
    let bytes = match crate::books::pdf::read(path) {
        Ok(bytes) => bytes,
        Err(err) => return Some(failed(&err)),
    };
    if crate::books::pdf::encrypted(&bytes) {
        return Some(Read {
            drm: true,
            ..Read::default()
        });
    }
    let sizes = match crate::books::pdf::sizes(renderer, bytes) {
        Ok(sizes) if sizes.is_empty() => {
            return Some(failed(&anyhow::anyhow!("the PDF has no pages")));
        }
        Ok(sizes) => sizes,
        Err(err) if crate::books::pdf::unreadable(&err) => return Some(failed(&err)),
        Err(err) => {
            tracing::warn!(
                path = %path.display(),
                error = format!("{err:#}"),
                "could not read a PDF this time; the next scan tries again"
            );
            return None;
        }
    };
    let side = |n: f32| (n.round() as u32).max(1);
    let pages = sizes
        .into_iter()
        .enumerate()
        .map(|(index, (width, height))| Page {
            name: index.to_string(),
            kind: None,
            double: width > height,
            chapter: None,
            width: side(width),
            height: side(height),
        })
        .collect();
    Some(Read {
        pages: Some(pages),
        cover: Some("0".to_owned()),
        ..Read::default()
    })
}
