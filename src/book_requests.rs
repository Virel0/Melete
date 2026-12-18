//! Requests for books, audiobooks and comics, as requests list them: what only those have
//! (an author, a language, a comic's volumes, a manga's colour). Lists give them only to a
//! client that asks for them by kind, so apps that know only films and music never meet one.

use serde::Serialize;

/// The kinds of book request.
pub const KINDS: [&str; 3] = ["book", "audiobook", "comic"];

/// What only a book request has, as its answer gives it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BookAsked {
    pub author: Option<String>,
    pub isbn: Option<String>,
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
            language: self.language,
            volumes,
            from_volume: self.from_volume,
            follow: self.follow,
            manga: self.manga,
            colour: self.colour,
        }))
    }
}
