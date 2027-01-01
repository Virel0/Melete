//! Open Library (openlibrary.org), for finding books to request by their title and author. Off
//! unless `MELETE_OPEN_LIBRARY=on`: the words searched for leave the server, so asking is a
//! choice, not a default. No key and no account; the User-Agent names only Melete and its
//! version, redirects aren't followed, requests keep to one a second and have a timeout, and
//! answers have a size cap.
//!
//! A search gives works: Open Library's id for each (`OL…W`), its title, first author, first
//! year, and the ISBNs of its editions, which are kept to check a download against later. The
//! works a search found are kept (`open_library_works`), so a request names one by its id and
//! takes the rest from what Open Library said; those no request or wanted book names are
//! forgotten [`KEPT_FOR`] after a search last listed them. Each work's cover id is kept too, so a
//! wanted book's cover can be fetched once and kept ([`covers`]).

use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use serde::Deserialize;
use sqlx::SqlitePool;
use tokio::sync::Mutex;

mod covers;
mod series;

pub use covers::{content_type, cover};
pub use series::InSeries;

const BASE: &str = "https://openlibrary.org";
const COVERS: &str = "https://covers.openlibrary.org";
/// A little over a second between requests.
const SPACING: Duration = Duration::from_millis(1100);
/// The largest answer read; 20 works with their ISBNs are a few hundred kilobytes at most.
const MAX_BYTES: usize = 4 * 1024 * 1024;
/// The most works a search gives.
const LIMIT: usize = 20;
/// The most ISBNs kept for one work.
pub const MOST_ISBNS: usize = 200;
/// How long a work no request names is kept after a search last listed it, in seconds.
pub const KEPT_FOR: i64 = 30 * 24 * 3600;

/// A work found: what a request for it keeps.
#[derive(Debug, Clone, PartialEq)]
pub struct Work {
    /// Open Library's work id, such as `OL45804W`.
    pub id: String,
    pub title: String,
    /// Its first author.
    pub author: String,
    /// The year it first came out, when known.
    pub year: Option<i64>,
    /// Its editions' ISBNs, as ISBN-13, each once, at most [`MOST_ISBNS`].
    pub isbns: Vec<String>,
}

/// An Open Library client that keeps to one request a second.
pub struct Client {
    http: crate::proxy::Http,
    base: String,
    /// For covers: redirects followed only to the Internet Archive's hosts.
    covers: crate::proxy::Http,
    covers_base: String,
    /// When the next request may go.
    next: Mutex<Instant>,
    spacing: Duration,
}

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    docs: Vec<Doc>,
}

#[derive(Deserialize)]
struct Doc {
    #[serde(default)]
    key: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    author_name: Vec<String>,
    first_publish_year: Option<i64>,
    #[serde(default)]
    isbn: Vec<String>,
    cover_i: Option<i64>,
}

/// Whether `id` is an Open Library work id: `OL`, 1 to 10 digits, `W`.
pub fn is_work_id(id: &str) -> bool {
    id.strip_prefix("OL")
        .and_then(|rest| rest.strip_suffix('W'))
        .is_some_and(|digits| {
            (1..=10).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit())
        })
}

impl Client {
    /// A client for openlibrary.org.
    ///
    /// # Errors
    ///
    /// Fails only when the HTTP client can't be built.
    pub fn new() -> anyhow::Result<Self> {
        Self::with_bases(BASE.into(), COVERS.into(), SPACING)
    }

    /// A client for another address, with its own spacing (for tests).
    ///
    /// # Errors
    ///
    /// Fails only when the HTTP client can't be built.
    #[cfg(test)]
    pub fn with_base(base: String, spacing: Duration) -> anyhow::Result<Self> {
        Self::with_bases(base.clone(), base, spacing)
    }

    /// A client for other addresses, its searches' and its covers', with its own spacing.
    ///
    /// # Errors
    ///
    /// Fails when the HTTP clients can't be built or the covers' address isn't one.
    pub fn with_bases(
        base: String,
        covers_base: String,
        spacing: Duration,
    ) -> anyhow::Result<Self> {
        let origin = reqwest::Url::parse(&covers_base)?;
        let covers = crate::proxy::Http::new(crate::proxy::Service::OpenLibrary, move |b| {
            let origin = origin.clone();
            b.timeout(Duration::from_secs(20))
                .redirect(crate::proxy::redirects(
                    2,
                    "redirected off Open Library's and the Internet Archive's hosts",
                    move |url| covers::may_follow(url, &origin),
                ))
                .user_agent(concat!("Melete/", env!("CARGO_PKG_VERSION")))
        })?;
        let http = crate::proxy::Http::new(crate::proxy::Service::OpenLibrary, |b| {
            b.timeout(Duration::from_secs(20))
                .redirect(reqwest::redirect::Policy::none())
                .user_agent(concat!("Melete/", env!("CARGO_PKG_VERSION")))
        })?;
        Ok(Self {
            http,
            base,
            covers,
            covers_base,
            next: Mutex::new(Instant::now()),
            spacing,
        })
    }

    /// Works whose title matches `title`, by `author` when given, as Open Library ranks them;
    /// one with no id, title or author is left out.
    #[cfg(test)]
    pub async fn search(&self, title: &str, author: Option<&str>) -> anyhow::Result<Vec<Work>> {
        Ok(self
            .search_with_covers(title, author)
            .await?
            .into_iter()
            .map(|(work, _)| work)
            .collect())
    }

    /// [`Client::search`], each work with its cover id when Open Library has a cover for it.
    pub async fn search_with_covers(
        &self,
        title: &str,
        author: Option<&str>,
    ) -> anyhow::Result<Vec<(Work, Option<i64>)>> {
        let limit = LIMIT.to_string();
        let mut query = vec![
            ("title", title),
            (
                "fields",
                "key,title,author_name,first_publish_year,isbn,cover_i",
            ),
            ("limit", &limit),
        ];
        if let Some(author) = author {
            query.push(("author", author));
        }
        let bytes = self.ask(&query).await?;
        let answer: Answer = serde_json::from_slice(&bytes)
            .map_err(|err| anyhow::anyhow!("Open Library's answer: {err}"))?;
        Ok(answer
            .docs
            .into_iter()
            .filter_map(|doc| {
                let cover = doc.cover_i.filter(|id| *id > 0);
                work(doc).map(|work| (work, cover))
            })
            .collect())
    }

    /// The answer to a search with `query`.
    async fn ask(&self, query: &[(&str, &str)]) -> anyhow::Result<Vec<u8>> {
        self.wait_turn().await;
        let mut response = self
            .http
            .get(format!("{}/search.json", self.base))
            .header("Accept", "application/json")
            .query(query)
            .send()
            .await
            .map_err(|err| anyhow::anyhow!("Open Library: {}", crate::proxy::said(err)))?;
        anyhow::ensure!(
            response.status().is_success(),
            "Open Library answered {}",
            response.status()
        );
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|err| anyhow::anyhow!("Open Library: {}", crate::proxy::said(err)))?
        {
            anyhow::ensure!(
                bytes.len() + chunk.len() <= MAX_BYTES,
                "Open Library's answer is too large"
            );
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }

    async fn wait_turn(&self) {
        let mut next = self.next.lock().await;
        let now = Instant::now();
        if *next > now {
            tokio::time::sleep(*next - now).await;
        }
        *next = Instant::now() + self.spacing;
    }
}

/// The client the whole server shares, so every search keeps to one request a second; None
/// when it can't be built. Whether it may be used is the setting's to say, asked each time
/// ([`crate::settings::open_library`]).
pub fn shared() -> Option<Arc<Client>> {
    static SHARED: OnceLock<Option<Arc<Client>>> = OnceLock::new();
    SHARED
        .get_or_init(|| Client::new().ok().map(Arc::new))
        .clone()
}

/// Keeps the works a search found, as listed `now`, and forgets those no request names that no
/// search has listed for [`KEPT_FOR`].
pub async fn keep(pool: &SqlitePool, works: &[Work], now: i64) -> anyhow::Result<()> {
    let mut tx = crate::db::write(pool).await?;
    for work in works {
        sqlx::query(
            "INSERT INTO open_library_works (id, title, author, year, isbns, seen_at)
             VALUES (?, ?, ?, ?, ?, ?)
             ON CONFLICT (id) DO UPDATE SET title = excluded.title, author = excluded.author,
                 year = excluded.year, isbns = excluded.isbns, seen_at = excluded.seen_at",
        )
        .bind(&work.id)
        .bind(&work.title)
        .bind(&work.author)
        .bind(work.year)
        .bind(serde_json::to_string(&work.isbns)?)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query(
        "DELETE FROM open_library_works WHERE seen_at < ?
           AND id NOT IN (SELECT ol_work_id FROM requests WHERE ol_work_id IS NOT NULL)
           AND id NOT IN (SELECT ol_work_id FROM wanted_books WHERE ol_work_id IS NOT NULL)",
    )
    .bind(now - KEPT_FOR)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Keeps each work's cover id, as a search listed it (none when it has no cover now).
pub async fn keep_covers(pool: &SqlitePool, covers: &[(&str, Option<i64>)]) -> sqlx::Result<()> {
    for (id, cover) in covers {
        sqlx::query("UPDATE open_library_works SET cover_id = ? WHERE id = ?")
            .bind(cover)
            .bind(id)
            .execute(pool)
            .await?;
    }
    Ok(())
}

/// A work a search found, as kept; None when none has, or it was forgotten.
pub async fn kept(pool: &SqlitePool, id: &str) -> anyhow::Result<Option<Work>> {
    let row: Option<(String, String, String, Option<i64>, String)> = sqlx::query_as(
        "SELECT id, title, author, year, isbns FROM open_library_works WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let Some((id, title, author, year, isbns)) = row else {
        return Ok(None);
    };
    Ok(Some(Work {
        id,
        title,
        author,
        year,
        isbns: serde_json::from_str(&isbns)?,
    }))
}

/// A search answer's work, when it has an id, a title and an author.
fn work(doc: Doc) -> Option<Work> {
    let id = doc.key.strip_prefix("/works/")?.to_owned();
    let author = doc.author_name.into_iter().find(|a| !a.trim().is_empty())?;
    let fits = |text: &str| (1..=300).contains(&text.trim().chars().count());
    if !is_work_id(&id) || !fits(&doc.title) || !fits(&author) {
        return None;
    }
    let mut isbns: Vec<String> = Vec::new();
    for isbn in doc
        .isbn
        .iter()
        .filter_map(|i| crate::books::naming::isbn13(i))
    {
        if isbns.len() == MOST_ISBNS {
            break;
        }
        if !isbns.contains(&isbn) {
            isbns.push(isbn);
        }
    }
    Some(Work {
        id,
        title: doc.title.trim().to_owned(),
        author: author.trim().to_owned(),
        year: doc.first_publish_year,
        isbns,
    })
}

#[cfg(test)]
pub mod testing {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use axum::extract::{Query, State};

    /// Each request's query, in order.
    pub type Log = Arc<Mutex<Vec<HashMap<String, String>>>>;

    /// A PNG's first bytes, as the fake's cover 1234.
    pub const COVER: &[u8] = b"\x89PNG\r\n\x1a\nnot really a png";

    /// A fake Open Library, with "Dune Messiah" second in a series, and titles that begin as
    /// other books' do ([`super::series`]): a search
    /// for "Dune" finds the novel (twice over, an ISBN-10 and
    /// its ISBN-13 among its editions', with cover 1234), one with no author, and one with no
    /// id; any other finds nothing. Its covers server has cover 1234 ([`COVER`]), sends
    /// cover 666 off to another host, and has no other. Each request's query is logged.
    pub async fn start() -> (super::Client, Log) {
        let log: Log = Arc::default();
        let router = axum::Router::new()
            .route(
                "/search.json",
                axum::routing::get(
                    |State(log): State<Log>,
                     Query(query): Query<HashMap<String, String>>| async move {
                        let title = query
                            .get("title")
                            .or(query.get("q"))
                            .cloned()
                            .unwrap_or_default();
                        log.lock().unwrap().push(query);
                        let docs = match title.as_str() {
                            "Dune" => serde_json::json!([
                                {"key": "/works/OL893415W", "title": "Dune",
                                 "author_name": ["Frank Herbert"], "first_publish_year": 1965,
                                 "isbn": ["0441172717", "9780441172719", "not an isbn"],
                                 "cover_i": 1234},
                                {"key": "/works/OL1W", "title": "Dune", "author_name": []},
                                {"key": "/authors/OL2A", "title": "Dune",
                                 "author_name": ["Someone"]},
                            ]),
                            "Dune Messiah" | "Dune Messiah: A Novel" => serde_json::json!([
                                {"title": "Dune Omnibus", "author_name": ["Frank Herbert"],
                                 "series_name": ["Omnibuses"], "series_position": ["9"]},
                                {"title": "Dune Messiah", "author_name": ["Frank Herbert"],
                                 "series_name": ["Dune", "Best of"], "series_position": ["2", "7"]},
                            ]),
                            "Mistborn" => serde_json::json!([
                                {"title": "Mistborn: The Well", "author_name": ["B. Sanderson"],
                                 "series_name": ["Mistborn"], "series_position": ["2"]},
                                {"title": "Mistborn", "author_name": ["B. Sanderson"]},
                            ]),
                            "Legion" => serde_json::json!([
                                {"title": "Legion: One", "author_name": ["B. Sanderson"],
                                 "series_name": ["Legion"], "series_position": ["1"]},
                                {"title": "Legion: Two", "author_name": ["B. Sanderson"],
                                 "series_name": ["Legion"], "series_position": ["2"]},
                            ]),
                            "Skyward" => serde_json::json!([
                                {"title": "Skyward: A Novel", "author_name": ["B. Sanderson"],
                                 "series_name": ["Skyward"], "series_position": ["1"]},
                            ]),
                            "isbn:9780441172719" => serde_json::json!([
                                {"title": "Dune", "author_name": ["Frank Herbert"],
                                 "series_name": ["Dune"], "series_position": ["1-3"]},
                            ]),
                            _ => serde_json::json!([]),
                        };
                        axum::Json(serde_json::json!({"numFound": 3, "docs": docs}))
                    },
                ),
            )
            .route(
                "/b/id/{file}",
                axum::routing::get(
                    |State(log): State<Log>,
                     axum::extract::Path(file): axum::extract::Path<String>,
                     Query(mut query): Query<HashMap<String, String>>| async move {
                        use axum::response::IntoResponse;
                        query.insert("cover".into(), file.clone());
                        log.lock().unwrap().push(query);
                        match file.as_str() {
                            "1234-M.jpg" => COVER.into_response(),
                            "666-M.jpg" => (
                                axum::http::StatusCode::FOUND,
                                [(axum::http::header::LOCATION, "http://elsewhere.example/x.jpg")],
                            )
                                .into_response(),
                            _ => axum::http::StatusCode::NOT_FOUND.into_response(),
                        }
                    },
                ),
            )
            .with_state(log.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let client = super::Client::with_base(format!("http://{address}"), Duration::ZERO).unwrap();
        (client, log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_search_gives_works_with_an_author_and_their_isbns_once_each() {
        let (client, log) = testing::start().await;
        let found = client.search("Dune", Some("Frank Herbert")).await.unwrap();
        assert_eq!(
            found,
            vec![Work {
                id: "OL893415W".into(),
                title: "Dune".into(),
                author: "Frank Herbert".into(),
                year: Some(1965),
                isbns: vec!["9780441172719".into()],
            }]
        );
        let asked = log.lock().unwrap().remove(0);
        assert_eq!(asked["title"], "Dune");
        assert_eq!(asked["author"], "Frank Herbert");
        assert_eq!(asked["limit"], "20");
        assert!(client.search("Nothing", None).await.unwrap().is_empty());
        assert!(!log.lock().unwrap()[0].contains_key("author"));
    }

    #[test]
    fn a_work_id_is_ol_digits_w() {
        assert!(is_work_id("OL893415W"));
        for bad in [
            "OL893415M",
            "ol893415W",
            "OLW",
            "OL12345678901W",
            "OL1W/../x",
        ] {
            assert!(!is_work_id(bad), "{bad}");
        }
    }

    #[tokio::test]
    async fn works_no_request_names_are_forgotten_a_month_after_a_search_listed_them() {
        let pool = crate::db::open_in_memory().await;
        let alice = crate::auth::testing::user(&pool, "alice", false).await;
        let work = |id: &str| Work {
            id: id.into(),
            title: "Dune".into(),
            author: "Frank Herbert".into(),
            year: None,
            isbns: vec!["9780441172719".into()],
        };
        keep(&pool, &[work("OL1W"), work("OL2W")], 0).await.unwrap();
        sqlx::query(
            "INSERT INTO requests (user_id, kind, title, author, ol_work_id, state, created_at)
             VALUES (?, 'book', 'Dune', 'Frank Herbert', 'OL2W', 'requested', 0)",
        )
        .bind(alice.id)
        .execute(&pool)
        .await
        .unwrap();
        keep(&pool, &[], KEPT_FOR).await.unwrap();
        assert!(kept(&pool, "OL1W").await.unwrap().is_some(), "not yet");
        keep(&pool, &[], KEPT_FOR + 1).await.unwrap();
        assert_eq!(kept(&pool, "OL1W").await.unwrap(), None);
        assert_eq!(kept(&pool, "OL2W").await.unwrap(), Some(work("OL2W")));
    }

    #[tokio::test]
    async fn requests_keep_to_their_spacing() {
        let (fake, _) = testing::start().await;
        let client = Client::with_base(fake.base.clone(), Duration::from_millis(300)).unwrap();
        let started = Instant::now();
        client.search("Dune", None).await.unwrap();
        client.search("Dune", None).await.unwrap();
        assert!(started.elapsed() >= Duration::from_millis(300));
    }
}
