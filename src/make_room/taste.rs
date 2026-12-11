//! Likely to watch: with the local AI built in and on, the titles that fit the taste of someone
//! still using Melete, read as the picks it would make for them ([`crate::local_ai::taste`]):
//! the titles nearest what they finished or put in their favourites that they haven't watched
//! and may see. Such a title is kept: never suggested for deleting. Without the local AI none
//! is, and nothing else changes. Worked out on the server from vectors it keeps; nothing leaves
//! it.

use std::collections::HashSet;

use sqlx::SqlitePool;

use crate::access::Access;

/// Every title (as whether it's a series, and its id) that fits the taste of someone still
/// using Melete as of `gone_before`: none unless the local AI is built in and on.
///
/// # Errors
///
/// When the database can't be read.
pub(super) async fn liked(
    pool: &SqlitePool,
    gone_before: i64,
) -> anyhow::Result<HashSet<(bool, i64)>> {
    let mut liked = HashSet::new();
    if !crate::local_ai::BUILT || !crate::local_ai::on(pool).await? {
        return Ok(liked);
    }
    let viewers: Vec<(i64, bool)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "WITH {} SELECT u.id, u.is_admin FROM users u WHERE u.id IN (SELECT id FROM active)
         ORDER BY u.id",
        super::people::ACTIVE.replace("?2", "?1")
    )))
    .bind(gone_before)
    .fetch_all(pool)
    .await?;
    for (user, admin) in viewers {
        let access = Access::of(pool, user, admin).await?;
        let picks = crate::local_ai::taste::picks(pool, user, &access).await?;
        liked.extend(
            picks
                .into_iter()
                .flatten()
                .map(|p| (p.title.series, p.title.id)),
        );
    }
    Ok(liked)
}
