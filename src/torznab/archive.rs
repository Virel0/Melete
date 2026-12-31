//! The Internet Archive (archive.org), for ebooks and comics: its search names the items, and an
//! item's own list says what its torrent holds. Books it lends are left out, as their torrents
//! hold no book.
//!
//! It makes an EPUB of every scan by machine, which reads badly, and keeps it among the item's
//! files; so an item is an EPUB only when that's what was uploaded, and otherwise the PDF of its
//! pages. An item's torrent is served by the Archive itself, whoever else has it.

use reqwest::Url;
use serde_json::Value;

use super::*;
use crate::search::comparable;

/// How many items one search has listed, and how many of the closest have their files read.
const LISTED: &str = "50";
const READ: usize = 6;
/// The same for comics, whose volumes are items of their own.
const READ_COMICS: usize = 12;

/// The largest item taken: a torrent brings the whole of it, a scan's page images included.
const LARGEST: u64 = 2 * 1024 * 1024 * 1024;

/// An item its search lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Its id, which its address and its torrent's name are made of.
    pub id: String,
    /// Its title.
    pub title: String,
    /// Who made it, as catalogues write them ("Surname, First, 1800-1870").
    pub creator: Option<String>,
    /// The language it says, in its own word or code.
    pub language: Option<String>,
    /// Its torrent's hash.
    pub infohash: Option<String>,
}

/// Searches the Archive for `query`; without one, its newest by name only, which is enough to see
/// that it answers. Comics are searched for when they're all that's `wanted`, else ebooks.
pub(super) async fn search(
    client: &Client,
    base: &str,
    query: Option<&str>,
    wanted: &[i64],
) -> Result<Vec<Item>, Error> {
    let base = base.trim_end_matches('/');
    let comics = !wanted.is_empty() && wanted.iter().all(|w| *w == 7030);
    let category = if comics { 7030 } else { 7020 };
    let asked = question(query, comics);
    let sort = if query.is_some() {
        "downloads desc"
    } else {
        "publicdate desc"
    };
    let answer = client
        .fetch(
            &format!("{base}/advancedsearch.php"),
            &[
                ("q", asked.as_str()),
                ("fl[]", "identifier,title,creator,language,btih"),
                ("sort[]", sort),
                ("rows", LISTED),
                ("output", "json"),
            ],
        )
        .await?;
    let mut found = parse_archive(&answer)?;
    if query.is_none() {
        return Ok(found
            .into_iter()
            .map(|f| Item {
                title: f.title,
                categories: vec![category],
                ..Item::default()
            })
            .collect());
    }
    // Every one has every word; the shortest names have the least else in them. Those as short
    // stay in the Archive's order, the most downloaded first.
    found.sort_by_key(|f| comparable(&f.title).split(' ').count());
    if comics {
        // One that names no volume is never taken: a whole series is one item of many gigabytes.
        found.retain(|f| crate::book_release::parse(&f.title).volumes.is_some());
    }
    let mut items = Vec::new();
    for item in found
        .into_iter()
        .take(if comics { READ_COMICS } else { READ })
    {
        let files = client
            .fetch(&format!("{base}/metadata/{}", item.id), &[])
            .await?;
        items.extend(parse_archive_item(&files, &item, category, base));
    }
    Ok(items)
}

/// What its search is asked: items whose title or maker has every word of `query`, with a
/// torrent, that anyone may download, as comic archives or as ebooks.
fn question(query: Option<&str>, comics: bool) -> String {
    let mut parts: Vec<String> = query
        .unwrap_or_default()
        .split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '’')
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty())
        // Letters, digits and apostrophes in quotes: nothing of a title is read as the search's
        // own signs.
        .map(|w| format!(r#"(title:"{w}" OR creator:"{w}")"#))
        .collect();
    parts.push("mediatype:texts".into());
    parts.push(r#"format:"Archive BitTorrent""#.into());
    parts.push(
        if comics {
            r#"format:("Comic Book ZIP" OR "Comic Book RAR")"#
        } else {
            r#"format:(EPUB OR "Text PDF" OR "Image Container PDF")"#
        }
        .into(),
    );
    format!(
        "{} AND NOT access-restricted-item:true",
        parts.join(" AND ")
    )
}

/// A field that's text, or a list of them, as catalogues give either.
fn words(value: &Value) -> Option<String> {
    let text = match value {
        Value::String(text) => text.clone(),
        Value::Array(list) => list
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", "),
        _ => return None,
    };
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

/// The items an answer of its search lists.
///
/// # Errors
///
/// [`Error::Malformed`] when it isn't one.
pub fn parse_archive(json: &str) -> Result<Vec<Found>, Error> {
    let answer: Value =
        serde_json::from_str(json).map_err(|err| Error::Malformed(err.to_string()))?;
    let Some(rows) = answer["response"]["docs"].as_array() else {
        return Err(Error::Malformed(
            "the Internet Archive's answer has no results list".into(),
        ));
    };
    let plain = |id: &str| {
        !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            && !id.starts_with('.')
    };
    Ok(rows
        .iter()
        .filter_map(|row| {
            Some(Found {
                id: row["identifier"]
                    .as_str()
                    .filter(|id| plain(id))?
                    .to_owned(),
                title: words(&row["title"])?,
                creator: words(&row["creator"]),
                language: words(&row["language"]),
                infohash: words(&row["btih"])
                    .filter(|h| h.len() == 40 && h.bytes().all(|b| b.is_ascii_hexdigit()))
                    .map(|h| h.to_ascii_lowercase()),
            })
        })
        .collect())
}

/// An item as a result, from its file list; None when what it holds isn't told apart (several
/// ebooks), isn't free to download, or is too large.
pub fn parse_archive_item(json: &str, item: &Found, category: i64, base: &str) -> Option<Item> {
    let answer: Value = serde_json::from_str(json).ok()?;
    let files = answer["files"].as_array()?;
    let mut size: u64 = 0;
    let (mut all, mut uploaded) = (Vec::new(), Vec::new());
    for file in files {
        let name = file["name"].as_str()?;
        if file["private"].as_str() == Some("true") {
            return None;
        }
        let length = file["size"].as_str().and_then(|s| s.parse::<u64>().ok());
        size = size.saturating_add(length.unwrap_or(0));
        all.push(name.to_owned());
        if file["source"].as_str() == Some("original") {
            uploaded.push(name.to_owned());
        }
    }
    let torrent = format!("{}_archive.torrent", item.id);
    if size > LARGEST || !all.contains(&torrent) {
        return None;
    }
    let format = if category == 7030 {
        crate::book_release::format_held(&uploaded, category)?
    } else {
        archive_format(&all, &uploaded)?
    };
    let mut url = Url::parse(base).ok()?;
    url.path_segments_mut()
        .ok()?
        .pop_if_empty()
        .extend(["download", &item.id, &torrent]);
    Some(Item {
        title: crate::book_release::full_name(
            &item.title,
            item.creator.as_deref(),
            Some(format),
            item.language.as_deref(),
        ),
        guid: Some(format!("archive:{}", item.id)),
        download_url: Some(url.into()),
        size: Some(size),
        categories: vec![category],
        infohash: item.infohash.clone(),
        ..Item::default()
    })
}

/// The format an item is an ebook in: EPUB when one was uploaded and it's the only one, else PDF
/// when it has one, uploaded or made of its scanned pages.
fn archive_format(all: &[String], uploaded: &[String]) -> Option<&'static str> {
    let count = |files: &[String], extension: &str| {
        files
            .iter()
            .filter(|f| f.to_lowercase().ends_with(extension))
            .count()
    };
    if count(uploaded, ".epub") == 1 && count(all, ".epub") == 1 {
        Some("EPUB")
    } else if count(all, ".pdf") == 1 {
        Some("PDF")
    } else {
        None
    }
}

#[cfg(test)]
mod tests;
