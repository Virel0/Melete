//! Nyaa's RSS feed: English-translated anime by title, and its English-translated Literature,
//! which holds manga and light novels together, for books and comics.

use super::*;

/// Searches Nyaa for `query`; without one, its newest. Only `wanted`'s kinds of release come
/// back: Literature is asked when books or comics are all that's asked for, anime otherwise.
pub(super) async fn search(
    client: &Client,
    url: &str,
    query: Option<&str>,
    wanted: &[i64],
) -> Result<Vec<Item>, Error> {
    let literature = !wanted.is_empty() && wanted.iter().all(|w| w / 1000 == 7);
    // Anime without its season and episode, which fansubs write as "- 05"; a series' number from
    // the first episode stays.
    let films = wanted.iter().any(|w| w / 1000 == 2);
    let words = query.map(|q| {
        if literature {
            q.to_owned()
        } else {
            nyaa_words(q, films).to_owned()
        }
    });
    let category = if literature { "3_1" } else { "1_2" };
    let mut asked = vec![("page", "rss"), ("c", category), ("f", "0")];
    if let Some(words) = words.as_deref() {
        asked.push(("q", words));
    }
    let xml = client.fetch(url.trim_end_matches('/'), &asked).await?;
    let mut items = parse_items(&xml)?;
    if !literature {
        // Series, and films among them.
        for item in &mut items {
            item.categories = vec![5070, 2000];
        }
        return Ok(items);
    }
    let books = wanted.iter().any(|w| matches!(w, 7000 | 7020));
    let comics = wanted.contains(&7030);
    for item in &mut items {
        // Nyaa doesn't tell them apart; what's asked for by itself is taken at its word.
        let novel = if books && comics {
            is_novel(&item.title)
        } else {
            books
        };
        item.categories = vec![if novel { 7020 } else { 7030 }];
    }
    Ok(items)
}

/// Whether a release in Nyaa's Literature is a novel by its name: it says so ("Light Novel",
/// "[LN]") or is an EPUB.
fn is_novel(name: &str) -> bool {
    name.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| matches!(word, "novel" | "novels" | "ln" | "epub"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_a_light_novel_from_a_manga_by_name() {
        for name in [
            "[TWeBL] Made-up Kingdom Vol. 11 (Light Novel) [EPUB]",
            "Made-up Kingdom Light Novels 1-4",
            "Made-up Kingdom v01-04 [LN]",
            "Made-up Kingdom Volume 3.epub",
        ] {
            assert!(is_novel(name), "{name}");
        }
        for name in [
            "Made-up Kingdom v01-04 (Digital) (1r0n)",
            "Novelty Shop v02 [CBZ]",
        ] {
            assert!(!is_novel(name), "{name}");
        }
    }
}
