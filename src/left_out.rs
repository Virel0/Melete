//! Titles a person keeps out of their own stats and yearly recap. What they watch or read of
//! them is still kept (`crate::own_history` has whether anything is), so letting one back in
//! brings it all back.

use sqlx::SqlitePool;

use crate::rankings::{Kind, Title};

/// SQL: whether user `?1` keeps out the title of `kind` with the id `id` (an expression,
/// constants only, never input), a book by its series too. An album never is.
pub fn sql(kind: Kind, id: &str) -> String {
    let is = match kind {
        Kind::Movie => format!("x.movie_id = {id}"),
        Kind::Series => format!("x.series_id = {id}"),
        Kind::Book => format!(
            "x.book_id = {id} OR x.book_series_id =
                 (SELECT xw.series_id FROM book_works xw WHERE xw.id = {id})"
        ),
        Kind::BookSeries => format!("x.book_series_id = {id}"),
        Kind::Album => "0".into(),
    };
    format!("EXISTS (SELECT 1 FROM stats_left_out x WHERE x.user_id = ?1 AND ({is}))")
}

#[derive(sqlx::FromRow)]
struct Row {
    movie_id: Option<i64>,
    series_id: Option<i64>,
    book_id: Option<i64>,
    book_series_id: Option<i64>,
    left_out_at: i64,
}

/// What a person keeps out, the last left out first, with when, in Unix seconds.
pub async fn all(pool: &SqlitePool, user_id: i64) -> sqlx::Result<Vec<(Title, i64)>> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT movie_id, series_id, book_id, book_series_id, left_out_at
         FROM stats_left_out WHERE user_id = ? ORDER BY left_out_at DESC, id DESC",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    let title = |row: &Row| {
        [
            (Kind::Movie, row.movie_id),
            (Kind::Series, row.series_id),
            (Kind::Book, row.book_id),
            (Kind::BookSeries, row.book_series_id),
        ]
        .into_iter()
        .find_map(|(kind, id)| Some((kind, id?)))
    };
    Ok(rows
        .iter()
        .filter_map(|row| Some((title(row)?, row.left_out_at)))
        .collect())
}

/// Leaves a title out; one already out keeps when it was. Never an album, which has no column.
pub async fn add(pool: &SqlitePool, user_id: i64, (kind, id): Title, now: i64) -> sqlx::Result<()> {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO stats_left_out (user_id, {}, left_out_at) VALUES (?, ?, ?)
         ON CONFLICT DO NOTHING",
        kind.column()
    )))
    .bind(user_id)
    .bind(id)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(())
}

/// Lets a title back in; one that isn't out stays as it is.
pub async fn remove(pool: &SqlitePool, user_id: i64, (kind, id): Title) -> sqlx::Result<()> {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "DELETE FROM stats_left_out WHERE user_id = ? AND {} = ?",
        kind.column()
    )))
    .bind(user_id)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}
