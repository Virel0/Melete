//! EBookBay (ebb.la), a public tracker of ebooks, comics and audiobooks with neither a feed nor
//! an API: its search page names the releases, and each one's own page has its hash, files,
//! author and language. Only the few closest to what's searched for have their page read, with a
//! pause between them.
//!
//! Its server shows the certificate of its sister site, so it's asked under that site's name,
//! with its own as the `Host`: the certificate is checked as any other, for the name it's for.

use std::time::Duration;

use reqwest::Url;
use scraper::{ElementRef, Html, Selector};

use super::*;
use crate::search::comparable;

/// Its host, and the site its server's certificate is for.
const HOST: &str = "ebb.la";
const CERTIFICATE_FOR: &str = "https://audiobookbay.lu";

/// How many releases' own pages one search reads, and the pause before each.
const READ: usize = 5;
const PAUSE: Duration = if cfg!(test) {
    Duration::ZERO
} else {
    Duration::from_secs(2)
};

/// A release its search page lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    /// Its name: "Title - Author", mostly.
    pub title: String,
    /// Its own page's path on the site.
    pub path: String,
    /// Torznab's category for the one it's under: comics, audiobooks, or ebooks for any other.
    pub category: i64,
}

/// Searches EBookBay for `query`; without one, its newest by name only, which is enough to see
/// that it answers. Only `wanted`'s categories come back.
pub(super) async fn search(
    client: &Client,
    base: &str,
    query: Option<&str>,
    wanted: &[i64],
) -> Result<Vec<Item>, Error> {
    let words = query.map(str::to_lowercase);
    let asked: Vec<(&str, &str)> = words.iter().map(|q| ("s", q.as_str())).collect();
    let mut listed = parse_ebookbay(&page(client, base, "/", &asked).await?)?;
    listed.retain(|l| wanted.iter().any(|w| same(*w, l.category)));
    let Some(query) = query else {
        return Ok(listed
            .into_iter()
            .map(|l| Item {
                title: l.title,
                categories: vec![l.category],
                ..Item::default()
            })
            .collect());
    };
    let mut items = Vec::new();
    for listed in closest(listed, query) {
        tokio::time::sleep(PAUSE).await;
        let html = page(client, base, &listed.path, &[]).await?;
        items.extend(parse_ebookbay_release(&html, &listed));
    }
    Ok(items)
}

/// Whether a release under `category` is what's asked for as `wanted`: Torznab's Books covers its
/// ebooks.
fn same(wanted: i64, category: i64) -> bool {
    wanted == category || (wanted == 7000 && category == 7020)
}

/// The releases whose own pages are read: those with half of the query's words or more in their
/// names, the most first. The site also searches descriptions, which name many other books.
fn closest(listed: Vec<Listed>, query: &str) -> Vec<Listed> {
    let query = comparable(query);
    let words: Vec<&str> = query.split(' ').collect();
    let mut found: Vec<(usize, Listed)> = listed
        .into_iter()
        .map(|l| {
            let title = comparable(&l.title);
            let has: Vec<&str> = title.split(' ').collect();
            (words.iter().filter(|w| has.contains(w)).count(), l)
        })
        .filter(|(has, _)| has * 2 >= words.len())
        .collect();
    found.sort_by_key(|(has, _)| std::cmp::Reverse(*has));
    found.into_iter().take(READ).map(|(_, l)| l).collect()
}

/// One of its pages.
async fn page(
    client: &Client,
    base: &str,
    path: &str,
    query: &[(&str, &str)],
) -> Result<String, Error> {
    let unusable = || Error::Unreachable("the indexer's address isn't one".into());
    let mut site = Url::parse(base).map_err(|_| unusable())?;
    let own = site.host_str() == Some(HOST);
    if own {
        site = Url::parse(CERTIFICATE_FOR).map_err(|_| unusable())?;
    }
    // Set, not joined: a path of "//another.site/" would lead there.
    site.set_path(path);
    let mut request = client.http().get(site).query(query);
    if own {
        request = request.header(reqwest::header::HOST, HOST);
    }
    client.read(request, false).await
}

/// `css` as a selector. Only called with those written out here, which the tests parse.
fn selector(css: &str) -> Selector {
    Selector::parse(css).expect("a valid selector")
}

fn text(element: ElementRef<'_>) -> String {
    let all: String = element.text().collect();
    all.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The releases its search page or its front page lists, none being a search nothing fits.
///
/// # Errors
///
/// [`Error::Malformed`] when it isn't one of its pages.
pub fn parse_ebookbay(html: &str) -> Result<Vec<Listed>, Error> {
    let document = Html::parse_document(html);
    let content = document
        .select(&selector("#content"))
        .next()
        .ok_or_else(|| Error::Malformed("it isn't one of EBookBay's pages".into()))?;
    let (link, under) = (selector(".postname a[href]"), selector(".writer"));
    let mut found = Vec::new();
    for post in content.select(&selector(".poststuff")) {
        let Some(link) = post.select(&link).next() else {
            continue;
        };
        // Only the path: the page is on this site whatever host the link names.
        let Some(path) = link
            .value()
            .attr("href")
            .and_then(|href| Url::parse("https://ebb.la/").ok()?.join(href).ok())
            .map(|url| url.path().to_owned())
        else {
            continue;
        };
        let under = post.select(&under).next().map(text).unwrap_or_default();
        found.push(Listed {
            title: text(link),
            path,
            category: category(&under),
        });
    }
    Ok(found)
}

/// Torznab's category for "E book under: Comics Tags: …".
fn category(under: &str) -> i64 {
    let name = under.split("Tags:").next().unwrap_or(under).to_lowercase();
    if name.contains("comics") {
        7030
    } else if name.contains("audio") {
        3030
    } else {
        7020
    }
}

/// A release's own page as a result, its name completed with the author, the one format its
/// files are in and its language, which the site gives beside it; None when it has no hash, or no
/// file that could be the only one of a book.
pub fn parse_ebookbay_release(html: &str, listed: &Listed) -> Option<Item> {
    let document = Html::parse_document(html);
    let table = document.select(&selector("table.torrent_info")).next()?;
    let (mut hash, mut size, mut trackers, mut files) = (None, None, Vec::new(), Vec::new());
    for row in table.select(&selector("tr")) {
        let cells: Vec<String> = row.select(&selector("td")).map(text).collect();
        match cells.as_slice() {
            [label, value] => match label.as_str() {
                "Info Hash:" => hash = Some(value.to_ascii_lowercase()),
                "File Size:" | "Combined File Size:" => size = bytes(value),
                "Announce URL:" | "Tracker:" if !trackers.contains(value) => {
                    trackers.push(value.clone());
                }
                _ => {}
            },
            // "A Book.epub 923.85 KBs"
            [file] => {
                if let Some((name, _)) = sized(file) {
                    files.push(name.to_owned());
                }
            }
            _ => {}
        }
    }
    let hash = hash.filter(|h| h.len() == 40 && h.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let said = |label: &str| {
        document
            .select(&selector(".entry"))
            .flat_map(|e| e.text())
            .find_map(|t| Some(t.trim().strip_prefix(label)?.trim().to_owned()))
            .filter(|t| !t.is_empty() && t.len() <= 200)
    };
    // One file isn't named, but the formats are.
    let format = if files.is_empty() {
        crate::book_release::parse(&said("Format(s):").unwrap_or_default()).format
    } else {
        Some(crate::book_release::format_held(&files, listed.category)?)
    };
    Some(Item {
        title: crate::book_release::full_name(
            &listed.title,
            said("Written by").as_deref(),
            format,
            said("Language:").as_deref(),
        ),
        guid: Some(format!("ebookbay:{hash}")),
        download_url: Some(magnet(&hash, &listed.title, &all_trackers(trackers))),
        size,
        // The seeds and peers it shows aren't today's: they're of trackers long gone. Left out,
        // so a release known to have seeders goes first.
        categories: vec![listed.category],
        infohash: Some(hash),
        ..Item::default()
    })
}

/// The trackers a release's magnet link names: its own, most of them gone by now, then those
/// most torrents are still found by.
fn all_trackers(mut own: Vec<String>) -> Vec<String> {
    own.retain(|t| {
        ["udp://", "http://", "https://"]
            .iter()
            .any(|s| t.starts_with(s))
    });
    own.truncate(8);
    own.extend(APIBAY_TRACKERS.map(str::to_owned));
    own
}

/// "A Book.epub 923.85 KBs" as the name and the size.
fn sized(line: &str) -> Option<(&str, u64)> {
    let (rest, unit) = line.rsplit_once(' ')?;
    let (name, number) = rest.rsplit_once(' ')?;
    let size = bytes(&format!("{number} {unit}"))?;
    Some((name.trim(), size))
}

/// "923.85 KBs", "46 Bytes" in bytes.
fn bytes(text: &str) -> Option<u64> {
    let (number, unit) = text.trim().split_once(' ')?;
    let unit = if unit == "Bytes" {
        "B"
    } else {
        unit.strip_suffix('s')?
    };
    with_decimal_unit(&format!("{number} {unit}"))
}

#[cfg(test)]
mod tests;
