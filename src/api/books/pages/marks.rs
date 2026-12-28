//! Bookmarks and highlights: each person's marks in books and comics, kept in step between their
//! devices. A device sends what changed on it, a batch at a time, and asks for everything that
//! changed since the cursor it was last given, over every book at once, deletions too. Each mark
//! has an id its device made, so sending one twice does nothing more, and the newest change to a
//! mark wins. Marks are for their person alone, in editions they may see; notes and words are
//! never logged, so nothing here that holds them can be printed (no `Debug`).

use std::collections::HashMap;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::super::super::ApiError;
use super::super::super::auth::CurrentUser;
use super::progress::names_a_resource;
use super::{Pages, edition, listen};

mod store;
#[cfg(test)]
pub(in crate::api::books) use store::{KEPT_DELETED_MS, MOST_DELETED, MOST_IN_EDITION, MOST_MARKS};

/// Most marks sent at once, and the largest request that carries them, in bytes.
const MOST_SENT: usize = 100;
pub(in crate::api::books) const MOST_BYTES: usize = 1 << 20;
/// Most marks answered at once, and how many when a device doesn't say.
const MOST_ANSWERED: i64 = 500;
const ANSWERED: i64 = 200;
/// Longest a mark's words, and its note, may be, and the words on either side, in characters.
const LONGEST_TEXT: usize = 4_000;
const LONGEST_NOTE: usize = 4_000;
const LONGEST_CONTEXT: usize = 200;
/// The furthest into a block a place can be: a block is never longer than its document.
const LAST_OFFSET: i64 = crate::books::epub::MOST_XML.cast_signed();

/// What a mark is.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
enum Kind {
    Bookmark,
    Highlight,
}

/// A highlight's colour: a small set every reader can show, in greys too.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
enum Colour {
    Yellow,
    Green,
    Blue,
    Pink,
    Purple,
}

/// A place in a chapter: the block, and the character in its text (`x`) as it's served, in
/// Unicode scalar values with the italic marks counted, as read-along counts.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Point {
    block: i64,
    offset: i64,
}

/// A mark's place and what it holds; a deleted mark has none.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Content {
    kind: Kind,
    /// The chapter (`chapters/c003.json`) or page (`p012.jpg`), as the manifest names it.
    href: String,
    /// Where it is in the chapter; none on a page.
    start: Option<Point>,
    /// The character after a highlight's last; none for a bookmark.
    end: Option<Point>,
    /// The words highlighted, or a few at the bookmark, without the italic marks.
    text: Option<String>,
    before: Option<String>,
    after: Option<String>,
    colour: Option<Colour>,
    note: Option<String>,
}

/// A mark as a device sends it.
#[derive(Deserialize)]
struct Sent {
    id: String,
    /// The edition's id, as text, as the library lists it.
    edition: String,
    /// When it was changed, in Unix milliseconds by the device's clock.
    updated: i64,
    #[serde(default)]
    deleted: bool,
}

/// A mark checked, all but for what's kept already.
struct Mark {
    id: String,
    edition: i64,
    updated: i64,
    /// None for a deletion.
    content: Option<Content>,
    /// Whether the edition has the chapter or page it names.
    there: bool,
    /// Whether the person may see the edition: a mark there can be deleted all the same.
    seen: bool,
}

/// A mark as it's kept, in the answers' shape: what it doesn't have is null.
#[derive(Serialize)]
pub(in crate::api::books) struct Kept {
    id: String,
    edition: String,
    updated: i64,
    deleted: bool,
    kind: Option<Kind>,
    href: Option<String>,
    start: Option<Point>,
    end: Option<Point>,
    text: Option<String>,
    before: Option<String>,
    after: Option<String>,
    colour: Option<Colour>,
    note: Option<String>,
}

/// What became of a mark sent.
#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    /// It's the one kept, now or since it was sent before.
    Saved,
    /// A newer change was kept already: `mark` is that one.
    Older,
    /// It can't be kept as it is.
    Invalid,
    /// No such edition the person may see, for now at least.
    NotFound,
    /// The person has as many marks as are kept, in the edition or in all.
    Full,
}

/// What a device is told of each mark it sent, in the order it sent them.
#[derive(Serialize)]
pub(in crate::api::books) struct Outcome {
    /// The mark's id, in lower case; none when it isn't a UUID.
    id: Option<String>,
    status: Status,
    /// The mark as kept, when it was saved or is older than that.
    mark: Option<Kept>,
    /// Why it wasn't kept, for a person to read.
    error: Option<&'static str>,
}

/// What's said of a mark in an edition that isn't there, or that the person may not see.
const NOT_FOUND: (Status, &str) = (Status::NotFound, "no such book or comic");

impl Outcome {
    fn refused(id: Option<String>, (status, why): (Status, &'static str)) -> Self {
        Self {
            id,
            status,
            mark: None,
            error: Some(why),
        }
    }
}

/// `POST /api/v1/books/marks`: marks as a device has them.
#[derive(Deserialize)]
pub(in crate::api::books) struct Batch {
    /// Each read on its own, so one that can't be doesn't hold up the others.
    marks: Vec<Value>,
}

/// What became of each.
#[derive(Serialize)]
pub(in crate::api::books) struct Outcomes {
    results: Vec<Outcome>,
}

/// `GET /api/v1/books/marks`'s options.
#[derive(Deserialize)]
pub(in crate::api::books) struct Asked {
    since: Option<String>,
    limit: Option<i64>,
}

/// What changed.
#[derive(Serialize)]
pub(in crate::api::books) struct Changes {
    marks: Vec<Kept>,
    cursor: String,
    more: bool,
}

/// How far a device has got: which order of changes it's in (another one after the database
/// went back to a copy), the last change it was given, and the last forgotten deletion it can't
/// have missed, as it started from the beginning after that.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Cursor {
    order: i64,
    seq: i64,
    from: i64,
}

impl Cursor {
    fn read(text: &str) -> Option<Self> {
        let number = |digits: &str| {
            (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
                .then(|| digits.parse().ok())
                .flatten()
        };
        let (order, rest) = text.split_once('.')?;
        let (seq, from) = rest.split_once('.')?;
        Some(Self {
            order: number(order)?,
            seq: number(seq)?,
            from: number(from)?,
        })
    }

    fn write(self) -> String {
        format!("{}.{}.{}", self.order, self.seq, self.from)
    }
}

/// `text` as a UUID in lower case, when it's one written out with its hyphens in either case.
fn uuid(text: &str) -> Option<String> {
    let fits = text.len() == 36
        && text.bytes().enumerate().all(|(at, b)| match at {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        });
    fits.then(|| text.to_ascii_lowercase())
}

/// Why `content` can't be kept in a book (`text`) or in what's made of pages, if it can't.
fn wrong(content: &Content, text: bool) -> Option<&'static str> {
    let long = |words: &Option<String>, most: usize| {
        words.as_ref().is_some_and(|w| w.chars().count() > most)
    };
    if long(&content.text, LONGEST_TEXT)
        || long(&content.note, LONGEST_NOTE)
        || long(&content.before, LONGEST_CONTEXT)
        || long(&content.after, LONGEST_CONTEXT)
    {
        return Some(
            "text and a note are at most 4,000 characters, and the words before and after 200",
        );
    }
    if content.kind == Kind::Bookmark
        && (content.end.is_some() || content.colour.is_some() || content.note.is_some())
    {
        return Some("a bookmark has no end, colour or note");
    }
    if !text {
        let on_page = content.start.is_none()
            && content.text.is_none()
            && content.before.is_none()
            && content.after.is_none();
        return match content.kind {
            Kind::Highlight => Some("a comic or PDF has bookmarks only"),
            Kind::Bookmark if on_page => None,
            Kind::Bookmark => Some("a bookmark on a page has its href alone"),
        };
    }
    let Some(start) = content.start else {
        return Some("a mark in a book has a start");
    };
    let blocks = i64::try_from(crate::books::shown::MOST_BLOCKS).unwrap_or(i64::MAX);
    let within =
        |at: Point| (0..blocks).contains(&at.block) && (0..=LAST_OFFSET).contains(&at.offset);
    if !within(start) || !content.end.is_none_or(within) {
        return Some("a block or an offset is past what a chapter can have");
    }
    if content.kind == Kind::Bookmark {
        return None;
    }
    let (Some(end), Some(words), Some(_)) = (content.end, &content.text, content.colour) else {
        return Some("a highlight has an end, its text and a colour");
    };
    if start >= end {
        return Some("a highlight's end is after its start");
    }
    if words.is_empty() {
        return Some("a highlight's text is the words highlighted");
    }
    // Every character of the text is in the range: more of them means the device counts
    // something else (bytes, say), or sent the words of another place.
    let longer =
        i64::try_from(words.chars().count()).map_or(true, |n| n > end.offset - start.offset);
    (start.block == end.block && longer).then_some("a highlight's text is longer than its range")
}

/// The editions a batch names, each looked up once: whether it's text, or none when the person
/// may not see it.
type Editions = HashMap<i64, Option<super::Edition>>;

/// The mark `value` is, checked but for what's kept already, or its id and why it's refused.
async fn checked(
    state: &Pages,
    current: &CurrentUser,
    editions: &mut Editions,
    value: Value,
) -> Result<Result<Mark, Outcome>, ApiError> {
    let id = value.get("id").and_then(Value::as_str).and_then(uuid);
    let refused = |status, why| Ok(Err(Outcome::refused(id.clone(), (status, why))));
    // What serde says of it could quote it, so it isn't passed on.
    let Ok(sent) = Sent::deserialize(&value) else {
        return refused(
            Status::Invalid,
            "a mark has an id, its edition as text and when it was updated",
        );
    };
    let Some(id) = uuid(&sent.id) else {
        return refused(Status::Invalid, "id is a UUID");
    };
    if sent.updated < 0 {
        return refused(Status::Invalid, "updated is a time in Unix milliseconds");
    }
    let content = if sent.deleted {
        None
    } else {
        match Content::deserialize(&value) {
            Ok(content) => Some(content),
            Err(_) => {
                return refused(
                    Status::Invalid,
                    "a mark that isn't deleted has a kind, an href and what goes with them",
                );
            }
        }
    };
    let Ok(number) = sent.edition.parse::<i64>() else {
        return refused(NOT_FOUND.0, NOT_FOUND.1);
    };
    if let std::collections::hash_map::Entry::Vacant(new) = editions.entry(number) {
        new.insert(edition(&state.pool, current, number).await?);
    }
    let Some(Some(edition)) = editions.get(&number) else {
        if content.is_none() {
            return Ok(Ok(Mark {
                id,
                edition: number,
                updated: sent.updated,
                content,
                there: true,
                seen: false,
            }));
        }
        return refused(NOT_FOUND.0, NOT_FOUND.1);
    };
    if listen::is_audio(&edition.format) {
        return refused(Status::Invalid, "marks are for books and comics");
    }
    let mut there = true;
    if let Some(content) = &content {
        if let Some(why) = wrong(content, edition.format == "epub") {
            return refused(Status::Invalid, why);
        }
        there = names_a_resource(&state.pool, edition, &content.href).await?;
    }
    Ok(Ok(Mark {
        id,
        edition: number,
        updated: sent.updated,
        content,
        there,
        seen: true,
    }))
}

/// `POST /api/v1/books/marks`: keeps each mark sent, unless a newer change to it is kept, and
/// says what became of each.
pub(in crate::api::books) async fn send(
    State(state): State<Pages>,
    Extension(current): Extension<CurrentUser>,
    Json(batch): Json<Batch>,
) -> Result<Json<Outcomes>, ApiError> {
    if batch.marks.len() > MOST_SENT {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "at most 100 marks are sent at once",
        ));
    }
    let mut editions = Editions::new();
    let mut marks = Vec::with_capacity(batch.marks.len());
    for value in batch.marks {
        marks.push(checked(&state, &current, &mut editions, value).await?);
    }
    let results = store::keep(&state.pool, current.user.id, marks).await?;
    Ok(Json(Outcomes { results }))
}

/// `GET /api/v1/books/marks`: the person's marks that changed since the cursor, in the order
/// they did, deletions too; without one, every mark they have.
pub(in crate::api::books) async fn changes(
    State(state): State<Pages>,
    Extension(current): Extension<CurrentUser>,
    Query(asked): Query<Asked>,
) -> Result<Json<Changes>, ApiError> {
    let bad = |why: &str| ApiError::new(StatusCode::BAD_REQUEST, why);
    let since = match asked.since.as_deref() {
        None => None,
        Some(text) => {
            Some(Cursor::read(text).ok_or_else(|| bad("since is a cursor an answer gave"))?)
        }
    };
    let limit = asked.limit.unwrap_or(ANSWERED);
    if !(1..=MOST_ANSWERED).contains(&limit) {
        return Err(bad("limit is 1 to 500"));
    }
    Ok(Json(
        store::changes(&state.pool, &current, since, limit).await?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_uuids_in_either_case() {
        let id = "3F2504E0-4F89-41D3-9A0C-0305E82C3301";
        assert_eq!(uuid(id), Some(id.to_lowercase()));
        for bad in [
            "",
            "3f2504e04f8941d39a0c0305e82c3301",
            "3f2504e0-4f89-41d3-9a0c-0305e82c330g",
            "3f2504e0-4f89-41d3-9a0c-0305e82c33011",
            "3f2504e0-4f89-41d3-9a0c0-305e82c3301",
        ] {
            assert_eq!(uuid(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_cursor_reads_as_it_was_written() {
        let cursor = Cursor {
            order: 99,
            seq: 12,
            from: 7,
        };
        assert!(Cursor::read(&cursor.write()) == Some(cursor));
        for bad in [
            "",
            "12",
            "12.7",
            "1.12.",
            ".12.7",
            "1.-1.0",
            "1.+1.0",
            "1.1.0.0",
            "1.1.x",
            "1.99999999999999999999.0",
        ] {
            assert!(Cursor::read(bad).is_none(), "{bad}");
        }
    }
}
