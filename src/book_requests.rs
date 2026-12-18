//! Requests for books, audiobooks and comics: a book or an audiobook by its title and author,
//! a comic or manga as a series (all of it, from a volume on, or some volumes), each in a
//! language, the requester's own unless they say. A manga also has a colour: coloured,
//! black-and-white or either, the requester's own preference unless they say, else the
//! admins' default for manga. They're asked for on a route of their own, kept with the other
//! requests, and approved, declined and withdrawn as those are; they join the wanted lists
//! (`wanted_books`, `wanted_comics`) where the book request defaults say. Lists give them only
//! to a client that asks for them by kind, so apps that know only films and music never meet one.
//!
//! What's in a library the requester may see already is refused, found by the same work key a
//! scan gives it (its author and title folded, or a comic's series and volume), or for a book
//! found on Open Library by any of its editions' ISBNs.
//!
//! A book or audiobook found by a search on Open Library is asked for by its work id: its title,
//! first author and editions' ISBNs are taken from what Open Library said, not from the client,
//! and the ISBNs are kept with the wanted book for checking a download against.

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::access::Access;
use crate::auth::User;
use crate::books::naming::{self, Number};
use crate::db::unix_now;
use crate::requests::{self, Choice, Refused, RequestView};
use crate::search_keys::fold;

mod approving;
mod found;
mod in_library;

pub use approving::*;
use found::*;
pub(crate) use in_library::work_in_library;
use in_library::*;

/// The kinds asked for here.
pub const KINDS: [&str; 3] = ["book", "audiobook", "comic"];

/// A manga's colours: coloured, black-and-white, or whichever is best.
pub const COLOURS: [&str; 3] = ["colour", "black_and_white", "either"];

/// The longest title or author taken.
const LONGEST: usize = 300;

/// The most volumes one request lists.
const MOST_VOLUMES: usize = 500;

/// A book, audiobook or comic request as asked for.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewBookRequest {
    /// "book", "audiobook" or "comic".
    pub kind: String,
    /// The book's title, or the comic's series.
    pub title: String,
    /// A book's or audiobook's author; needed for those.
    pub author: Option<String>,
    /// An ISBN (10 or 13 digits), kept as ISBN-13.
    pub isbn: Option<String>,
    /// Open Library's id for the work, from a search ([`crate::open_library`]).
    pub ol_work_id: Option<String>,
    /// MangaUpdates' id for a comic series, from a search ([`crate::mangaupdates`]).
    pub mu_series_id: Option<i64>,
    /// A language code; left out for the requester's own.
    pub language: Option<String>,
    /// A comic's volumes asked for, as numbers ("1", "10.5"); left out for all of it.
    pub volumes: Option<Vec<String>>,
    /// A comic's volumes from this one on, instead of listing them.
    pub from_volume: Option<String>,
    /// Whether a comic's later volumes are wanted as they come out; left out for yes unless
    /// volumes are listed.
    pub follow: Option<bool>,
    /// Whether a comic is a manga.
    pub manga: Option<bool>,
    /// A manga's colour; left out for the requester's preference.
    pub colour: Option<String>,
    /// See [`Choice::library_id`]; an admin's.
    pub library_id: Option<i64>,
    /// See [`Choice::monitored`]; an admin's.
    pub monitored: Option<bool>,
    /// See [`Choice::search_now`]; an admin's.
    pub search_now: Option<bool>,
}

impl NewBookRequest {
    /// What it chooses instead of the defaults.
    pub fn choice(&self) -> Choice {
        Choice {
            library_id: self.library_id,
            monitored: self.monitored,
            search_now: self.search_now,
            ..Choice::default()
        }
    }
}

/// What only a book request has, as its answer gives it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BookAsked {
    pub author: Option<String>,
    pub isbn: Option<String>,
    pub ol_work_id: Option<String>,
    pub mu_series_id: Option<i64>,
    pub language: Option<String>,
    /// A comic's volumes listed, null for all of them or from one on.
    pub volumes: Option<Vec<String>>,
    pub from_volume: Option<String>,
    pub follow: Option<bool>,
    pub manga: Option<bool>,
    pub colour: Option<String>,
}

/// A request's book columns, as read with it.
#[derive(Debug, Default, sqlx::FromRow)]
pub struct BookRow {
    author: Option<String>,
    isbn: Option<String>,
    ol_work_id: Option<String>,
    mu_series_id: Option<i64>,
    language: Option<String>,
    volumes: Option<String>,
    from_volume: Option<String>,
    follow: Option<bool>,
    manga: Option<bool>,
    colour: Option<String>,
}

impl BookRow {
    /// What a request of `kind` adds to its answer: nothing unless it's a book's.
    pub fn asked(self, kind: &str) -> anyhow::Result<Option<BookAsked>> {
        if !KINDS.contains(&kind) {
            return Ok(None);
        }
        let volumes = match self.volumes {
            Some(json) => Some(serde_json::from_str(&json)?),
            None => None,
        };
        Ok(Some(BookAsked {
            author: self.author,
            isbn: self.isbn,
            ol_work_id: self.ol_work_id,
            mu_series_id: self.mu_series_id,
            language: self.language,
            volumes,
            from_volume: self.from_volume,
            follow: self.follow,
            manga: self.manga,
            colour: self.colour,
        }))
    }
}

/// A request checked and filled in, as it's kept.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Asked {
    pub(crate) kind: &'static str,
    pub(crate) title: String,
    pub(crate) author: Option<String>,
    pub(crate) isbn: Option<String>,
    /// The Open Library work it names, and that work's editions' ISBNs.
    pub(crate) ol_work_id: Option<String>,
    pub(crate) isbns: Vec<String>,
    /// The MangaUpdates series it names.
    pub(crate) mu_series_id: Option<i64>,
    pub(crate) language: Option<String>,
    pub(crate) volumes: Option<Vec<Number>>,
    pub(crate) from_volume: Option<Number>,
    pub(crate) follow: Option<bool>,
    pub(crate) manga: Option<bool>,
    pub(crate) colour: Option<String>,
}

/// Trims `text` and checks it's 1 to [`LONGEST`] characters, or says why not.
fn named(text: &str, what: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > LONGEST || fold(text).is_empty() {
        return Err(format!(
            "{what} is 1 to {LONGEST} characters, with a letter or digit"
        ));
    }
    Ok(text.to_owned())
}

/// A volume number as written, or why it isn't one.
fn volume(text: &str) -> Result<Number, String> {
    Number::parse(text).ok_or_else(|| format!("\"{text}\" isn't a volume number"))
}

/// Checks what's asked for and puts it as it's kept, or says what's wrong. The language and
/// colour are filled in later from the requester's own.
fn check(new: &NewBookRequest) -> Result<Asked, String> {
    let Some(&kind) = KINDS.iter().find(|k| **k == new.kind) else {
        return Err("kind is book, audiobook or comic".into());
    };
    let comic = kind == "comic";
    let title = named(&new.title, if comic { "the series" } else { "title" })?;
    let author = match (&new.author, comic) {
        (Some(author), false) => Some(named(author, "author")?),
        (None, false) => return Err(format!("a {kind} is asked for with its author")),
        (Some(_), true) => return Err("a comic is asked for by its series alone".into()),
        (None, true) => None,
    };
    let isbn = match &new.isbn {
        Some(_) if comic => return Err("an ISBN is for a book or audiobook".into()),
        Some(isbn) => Some(naming::isbn13(isbn).ok_or("isbn isn't a valid ISBN")?),
        None => None,
    };
    match &new.ol_work_id {
        Some(_) if comic => return Err("ol_work_id is for a book or audiobook".into()),
        Some(id) if !crate::open_library::is_work_id(id) => {
            return Err("ol_work_id is an Open Library work id, such as OL45804W".into());
        }
        _ => {}
    }
    if new.mu_series_id.is_some_and(|id| !comic || id < 1) {
        return Err("mu_series_id is a MangaUpdates series id, for a comic".into());
    }
    let language = match &new.language {
        Some(code) => Some(
            crate::languages::Language::parse(code)
                .ok_or("language is a code such as en or pt-BR")?
                .code(),
        ),
        None => None,
    };
    let comic_only = new.volumes.is_some()
        || new.from_volume.is_some()
        || new.follow.is_some()
        || new.manga.is_some();
    if !comic && comic_only {
        return Err("volumes, from_volume, follow and manga are for a comic".into());
    }
    if new.volumes.is_some() && new.from_volume.is_some() {
        return Err("list volumes or give from_volume, not both".into());
    }
    let volumes = match &new.volumes {
        Some(list) if list.is_empty() || list.len() > MOST_VOLUMES => {
            return Err(format!("volumes lists 1 to {MOST_VOLUMES} volumes"));
        }
        Some(list) => {
            let mut numbers: Vec<Number> = Vec::new();
            for number in list.iter().map(|v| volume(v)) {
                let number = number?;
                if !numbers.contains(&number) {
                    numbers.push(number);
                }
            }
            numbers.sort_by(|a, b| a.value.total_cmp(&b.value));
            Some(numbers)
        }
        None => None,
    };
    let from_volume = new.from_volume.as_deref().map(volume).transpose()?;
    let manga = comic.then(|| new.manga.unwrap_or(false));
    // A series found on MangaUpdates is a manga by its kind there unless the request says; its
    // colour is checked once that's known.
    let maybe_manga = manga == Some(true) || (new.mu_series_id.is_some() && new.manga.is_none());
    let colour = match (&new.colour, maybe_manga) {
        (Some(colour), true) if COLOURS.contains(&colour.as_str()) => Some(colour.clone()),
        (Some(_), true) => return Err("colour is colour, black_and_white or either".into()),
        (Some(_), _) => return Err("colour is for a manga".into()),
        (None, _) => None,
    };
    Ok(Asked {
        kind,
        title,
        author,
        isbn,
        ol_work_id: new.ol_work_id.clone(),
        isbns: Vec::new(),
        mu_series_id: new.mu_series_id,
        language,
        follow: comic.then(|| new.follow.unwrap_or(volumes.is_none())),
        volumes,
        from_volume,
        manga,
        colour,
    })
}

/// The requester's own language for books of `kind`: for an audiobook the first they listen
/// in, else the first they read in (their subtitles'), then the other.
async fn own_language(pool: &SqlitePool, user_id: i64, kind: &str) -> sqlx::Result<Option<String>> {
    let (first, second) = match kind {
        "audiobook" => ("audio_languages", "subtitle_languages"),
        _ => ("subtitle_languages", "audio_languages"),
    };
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT coalesce(json_extract({first}, '$[0]'), json_extract({second}, '$[0]'))
         FROM user_languages WHERE user_id = ?"
    )))
    .bind(user_id)
    .fetch_optional(pool)
    .await
    .map(Option::flatten)
}

/// The colour a manga is wanted in when its request doesn't say: the requester's preference,
/// else the admins' default for manga, else either.
pub async fn own_colour(pool: &SqlitePool, user_id: i64) -> sqlx::Result<String> {
    let colour: Option<String> = sqlx::query_scalar(
        "SELECT coalesce(
             (SELECT manga_colour FROM user_reading WHERE user_id = ?),
             (SELECT colour FROM book_request_defaults WHERE kind = 'manga'))",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await?;
    Ok(colour.unwrap_or_else(|| "either".into()))
}

/// Records a book request and, for an admin, a user whose requests are let through, or
/// something already wanted, approves it at once. What's in a library the requester may see
/// already is refused.
pub async fn create(
    pool: &SqlitePool,
    user: &User,
    access: &Access,
    new: NewBookRequest,
) -> anyhow::Result<Result<RequestView, Refused>> {
    let choice = new.choice();
    if choice.chooses() && !user.is_admin {
        return Ok(Err(Refused::Invalid(
            "only an admin chooses where a request goes and how it's looked for".into(),
        )));
    }
    let mut asked = match check(&new) {
        Ok(asked) => asked,
        Err(why) => return Ok(Err(Refused::Invalid(why))),
    };
    if let Some(id) = &asked.ol_work_id {
        let Some(work) = crate::open_library::kept(pool, id).await? else {
            return Ok(Err(Refused::Invalid(
                "ol_work_id names no work a search found lately; search for it again".into(),
            )));
        };
        (asked.title, asked.author, asked.isbns) = (work.title, Some(work.author), work.isbns);
    }
    if asked.language.is_none() {
        asked.language = own_language(pool, user.id, asked.kind).await?;
    }
    if let Err(refused) = from_mangaupdates(pool, &new, &mut asked).await? {
        return Ok(Err(refused));
    }
    if asked.manga == Some(true) && asked.colour.is_none() {
        asked.colour = Some(own_colour(pool, user.id).await?);
    }
    coloured_edition(pool, &mut asked).await?;
    if let Some(why) = in_library(pool, access, &asked).await? {
        return Ok(Err(Refused::Conflict(why)));
    }
    let (id, reopened) = match record(pool, user, &asked).await? {
        Ok(recorded) => recorded,
        Err(refused) => return Ok(Err(refused)),
    };
    let wanted_already = wanted(pool, &asked).await?.is_some();
    let let_through: bool = user.is_admin
        || sqlx::query_scalar("SELECT requests_approved = 1 FROM users WHERE id = ?")
            .bind(user.id)
            .fetch_one(pool)
            .await?;
    if wanted_already || let_through {
        let by = (!wanted_already).then_some(user.id);
        match approve_request(pool, id, by, &choice).await? {
            Err(refused @ (Refused::Invalid(_) | Refused::NoLibrary(_))) if choice.chooses() => {
                requests::restore_or_drop(pool, id, reopened).await?;
                return Ok(Err(refused));
            }
            Err(refused) => {
                tracing::info!(request = id, why = %refused, "a request couldn't be approved at once");
            }
            Ok(()) => {}
        }
    }
    Ok(Ok(requests::get(pool, id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("request {id} vanished"))?))
}

/// Records what's asked for: a new request, or the user's approved one again when what it
/// became was taken off the wanted list; refused when their request for it is still open.
async fn record(
    pool: &SqlitePool,
    user: &User,
    asked: &Asked,
) -> anyhow::Result<Result<(i64, Option<requests::Was>), Refused>> {
    let volumes = asked
        .volumes
        .as_ref()
        .map(|v| serde_json::to_string(&v.iter().map(|n| &n.text).collect::<Vec<_>>()))
        .transpose()?;
    let id: Option<i64> = sqlx::query_scalar(
        "INSERT INTO requests (user_id, kind, title, author, isbn, ol_work_id, mu_series_id,
             language, volumes, from_volume, follow, manga, colour, state, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'requested', ?)
         ON CONFLICT DO NOTHING RETURNING id",
    )
    .bind(user.id)
    .bind(asked.kind)
    .bind(&asked.title)
    .bind(&asked.author)
    .bind(&asked.isbn)
    .bind(&asked.ol_work_id)
    .bind(asked.mu_series_id)
    .bind(&asked.language)
    .bind(volumes)
    .bind(asked.from_volume.as_ref().map(|n| &n.text))
    .bind(asked.follow)
    .bind(asked.manga)
    .bind(&asked.colour)
    .bind(unix_now())
    .fetch_optional(pool)
    .await?;
    if let Some(id) = id {
        return Ok(Ok((id, None)));
    }
    // The one open request for the same thing, as the requests_once index tells them apart.
    let open: i64 = sqlx::query_scalar(
        "SELECT id FROM requests WHERE user_id = ? AND kind = ? AND state != 'declined'
           AND lower(title || '␟' || coalesce(author, '')) = lower(? || '␟' || coalesce(?, ''))",
    )
    .bind(user.id)
    .bind(asked.kind)
    .bind(&asked.title)
    .bind(&asked.author)
    .fetch_optional(pool)
    .await?
    .unwrap_or_default();
    Ok(match requests::reopen_unfollowed(pool, open).await? {
        Some(was) => Ok((open, Some(was))),
        None => Err(Refused::Already(open)),
    })
}

#[cfg(test)]
mod tests;
