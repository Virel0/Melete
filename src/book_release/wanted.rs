//! What a wanted book or comic asks of a release, read from the wanted lists, with the volumes
//! of a comic the comics libraries already have.

use sqlx::SqlitePool;

use super::{Wanted, Wants};

/// The wanted book or audiobook `id`, if there is one.
pub async fn wanted_book(pool: &SqlitePool, id: i64) -> anyhow::Result<Option<Wanted>> {
    let row: Option<(String, String, String, Option<String>)> =
        sqlx::query_as("SELECT kind, title, author, language FROM wanted_books WHERE id = ?")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    Ok(row.map(|(kind, title, author, language)| Wanted {
        kind,
        title,
        author: Some(author),
        language,
        colour: None,
        wants: Wants::All,
        have: Vec::new(),
    }))
}

/// The wanted comic series `id`, if there is one.
pub async fn wanted_comic(pool: &SqlitePool, id: i64) -> anyhow::Result<Option<Wanted>> {
    type Row = (
        String,
        Option<String>,
        Option<String>,
        String,
        Option<f64>,
        String,
        String,
    );
    let row: Option<Row> = sqlx::query_as(
        "SELECT w.title, w.colour, w.language, w.wants, w.from_order,
             (SELECT coalesce(json_group_array(number_order), '[]')
              FROM wanted_comic_volumes WHERE comic_id = w.id),
             (SELECT coalesce(json_group_array(DISTINCT k.series_order), '[]') FROM book_series s
              JOIN book_works k ON k.series_id = s.id AND k.series_order IS NOT NULL
              JOIN book_editions e ON e.work_id = k.id AND e.missing_since IS NULL
              JOIN libraries l ON l.id = e.library_id AND l.kind = 'comics'
              WHERE s.key = w.key)
         FROM wanted_comics w WHERE w.id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let Some((title, colour, language, wants, from, listed, have)) = row else {
        return Ok(None);
    };
    let listed: Vec<f64> = serde_json::from_str(&listed)?;
    let wants = match (wants.as_str(), from) {
        ("from", Some(from)) => Wants::From(from, listed),
        ("listed", _) => Wants::Listed(listed),
        _ => Wants::All,
    };
    Ok(Some(Wanted {
        kind: "comic".to_owned(),
        title,
        author: None,
        language,
        colour,
        wants,
        have: serde_json::from_str(&have)?,
    }))
}
