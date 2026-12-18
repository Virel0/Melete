//! Whether what a book request asks for is in a library the requester may see already: a
//! book's or audiobook's work in a library of that kind, or every volume a comic request
//! lists, by the same keys a scan gives them. What's only in libraries hidden from them isn't
//! there to them, so they can still ask for it.

use super::*;

/// Why it can't be asked for, when it's in a library the requester may see already.
pub(super) async fn in_library(
    pool: &SqlitePool,
    access: &Access,
    asked: &Asked,
) -> anyhow::Result<Option<String>> {
    let seen = access.edition_sql("e");
    let library_kind = match asked.kind {
        "book" => "books",
        "audiobook" => "audiobooks",
        _ => "comics",
    };
    if let Some(author) = &asked.author {
        let there: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT EXISTS (SELECT 1 FROM book_works w
                 JOIN book_editions e ON e.work_id = w.id AND e.missing_since IS NULL
                 JOIN libraries l ON l.id = e.library_id AND l.kind = ?
                 WHERE w.key = ? AND {seen})"
        )))
        .bind(library_kind)
        .bind(book_key(author, &asked.title))
        .fetch_one(pool)
        .await?;
        return Ok(there.then(|| format!("the {} is in the library already", asked.kind)));
    }
    let Some(volumes) = &asked.volumes else {
        return Ok(None);
    };
    let series = fold(&asked.title);
    for number in volumes {
        let there: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT EXISTS (SELECT 1 FROM book_works w
                 JOIN book_editions e ON e.work_id = w.id AND e.missing_since IS NULL
                 JOIN libraries l ON l.id = e.library_id AND l.kind = 'comics'
                 WHERE w.key = ? AND {seen})"
        )))
        .bind(format!("series:{series}\u{1f}{}", number.text))
        .fetch_one(pool)
        .await?;
        if !there {
            return Ok(None);
        }
    }
    Ok(Some(
        "every volume asked for is in the library already".into(),
    ))
}
