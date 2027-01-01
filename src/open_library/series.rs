//! The series Open Library has a book in, and its number there.

use serde::Deserialize;

use super::Client;
use crate::books::naming::Number;
use crate::search::comparable;

/// A book's series as Open Library has it.
#[derive(Debug, Clone, PartialEq)]
pub struct InSeries {
    pub name: String,
    /// None when it gives none, or more than one ("1-3", all of them in one book).
    pub number: Option<Number>,
}

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    docs: Vec<Doc>,
}

#[derive(Deserialize)]
struct Doc {
    #[serde(default)]
    title: String,
    #[serde(default)]
    author_name: Vec<String>,
    #[serde(default)]
    series_name: Vec<String>,
    #[serde(default)]
    series_position: Vec<String>,
}

const FIELDS: &str = "title,author_name,series_name,series_position";

impl Client {
    /// The series the book `title` by `author` is in, asked by its ISBN when it has one, which
    /// finds it in any language, and by its title and author when that finds nothing. A work of
    /// another author, or found by title and called something else, is never used.
    ///
    /// # Errors
    ///
    /// When Open Library can't be asked, or doesn't answer as it should.
    pub async fn series_of(
        &self,
        title: &str,
        author: &str,
        isbn: Option<&str>,
    ) -> anyhow::Result<Option<InSeries>> {
        if let Some(isbn) = isbn {
            let docs = self.docs(&[("q", &format!("isbn:{isbn}"))]).await?;
            if let Some(doc) = docs.iter().find(|d| d.is_by(author)) {
                return Ok(doc.series());
            }
        }
        let mut docs = self.docs(&[("title", title), ("author", author)]).await?;
        docs.retain(|d| d.is_by(author) && same(&d.title, title));
        // Called exactly that, it's the book. What's called that with more behind it may be its
        // subtitle or another book ("Mistborn: The Well of Ascension"): believed only when no
        // book is called exactly that, and when all of them are in one place.
        let exact = |d: &&Doc| comparable(&d.title) == comparable(title);
        if docs.iter().any(|d| exact(&d)) {
            return Ok(docs.iter().filter(exact).find_map(Doc::series));
        }
        let mut places = docs.iter().map(Doc::series);
        let first = places.next().flatten();
        Ok(first.filter(|first| places.all(|p| p.as_ref() == Some(first))))
    }

    async fn docs(&self, asked: &[(&str, &str)]) -> anyhow::Result<Vec<Doc>> {
        let mut query = vec![("fields", FIELDS), ("limit", "10")];
        query.extend(asked);
        let bytes = self.ask(&query).await?;
        let answer: Answer = serde_json::from_slice(&bytes)
            .map_err(|err| anyhow::anyhow!("Open Library's answer: {err}"))?;
        Ok(answer.docs)
    }
}

impl Doc {
    fn is_by(&self, author: &str) -> bool {
        let wanted = comparable(author);
        let wanted: Vec<&str> = wanted.split(' ').filter(|w| !w.is_empty()).collect();
        !wanted.is_empty()
            && self.author_name.iter().any(|name| {
                let name = comparable(name);
                let name: Vec<&str> = name.split(' ').filter(|w| !w.is_empty()).collect();
                let all = |some: &[&str], of: &[&str]| some.iter().all(|w| of.contains(w));
                !name.is_empty() && (all(&wanted, &name) || all(&name, &wanted))
            })
    }

    fn series(&self) -> Option<InSeries> {
        let name = self.series_name.first()?.trim();
        if !(1..=200).contains(&name.chars().count()) {
            return None;
        }
        // Positions go with names only when there are as many.
        let number = (self.series_position.len() == self.series_name.len())
            .then(|| Number::parse(&self.series_position[0]))
            .flatten();
        Some(InSeries {
            name: name.to_owned(),
            number,
        })
    }
}

/// Whether two titles are one book's: the same, or the same but for one's subtitle.
fn same(a: &str, b: &str) -> bool {
    let main = |title: &str| comparable(title.split(&[':', '('][..]).next().unwrap_or(title));
    let (whole_a, whole_b) = (comparable(a), comparable(b));
    whole_a == whole_b || main(a) == whole_b || main(b) == whole_a
}

#[cfg(test)]
mod tests {
    use super::super::testing;
    use super::*;

    #[tokio::test]
    async fn a_books_series_is_its_own_works_and_no_others() {
        let (client, log) = testing::start().await;
        let messiah = client
            .series_of("Dune Messiah: A Novel", "Herbert, Frank", None)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(messiah.name, "Dune");
        assert_eq!(messiah.number.map(|n| n.text).as_deref(), Some("2"));
        let sent = log.lock().unwrap().pop().unwrap();
        let mut keys: Vec<&str> = sent.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["author", "fields", "limit", "title"]);

        // By another author, or another title, it isn't the book.
        for (title, author) in [
            ("Dune Messiah", "Someone Else"),
            ("The Messiah", "Frank Herbert"),
        ] {
            assert_eq!(client.series_of(title, author, None).await.unwrap(), None);
        }

        // By ISBN first, whatever its title is here; no title is sent when that finds it.
        log.lock().unwrap().clear();
        let trilogy = client
            .series_of("Der Wüstenplanet", "Frank Herbert", Some("9780441172719"))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(trilogy.name, "Dune");
        assert_eq!(trilogy.number, None, "three books in one have no number");
        let sent = log.lock().unwrap().clone();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["q"], "isbn:9780441172719");
        assert!(!sent[0].contains_key("title"));
    }

    #[tokio::test]
    async fn another_book_beginning_the_same_lends_no_series() {
        let (client, _) = testing::start().await;
        let of = async |title| client.series_of(title, "B. Sanderson", None).await.unwrap();
        assert_eq!(of("Mistborn").await, None, "the book itself has none");
        assert_eq!(of("Legion").await, None, "two books, each in its own place");
        let only = of("Skyward").await.unwrap();
        assert_eq!(only.number.map(|n| n.text).as_deref(), Some("1"));
    }

    #[test]
    fn one_title_may_leave_out_the_others_subtitle() {
        assert!(same("Dune", "Dune: A Novel"));
        assert!(same("The Final Empire (Mistborn, #1)", "Final Empire"));
        assert!(!same("Mistborn: One", "Mistborn: Two"));
        assert!(!same("Dune", "Dune Messiah"));
    }
}
