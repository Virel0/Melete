//! Whose requests are approved at once, for which kinds, and why one that should have been
//! still waits.

use super::*;

/// The kinds a user's requests are let through by, as [`SERVICE`] places a request.
pub const SERVICES: [&str; 8] = [
    "movies",
    "series",
    "anime",
    "music",
    "books",
    "audiobooks",
    "comics",
    "manga",
];

/// Whether `user`'s request `id` is approved at once: an admin's always is, anyone else's when
/// they're let through for everything or for its kind.
pub(crate) async fn goes_through(pool: &SqlitePool, user: &User, id: i64) -> anyhow::Result<bool> {
    if user.is_admin {
        return Ok(true);
    }
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT EXISTS (SELECT 1 FROM users WHERE id = ?1 AND requests_approved = 1)
             OR EXISTS (SELECT 1 FROM requests r
                        JOIN request_approvals a ON a.user_id = ?1 AND a.service = ({SERVICE})
                        WHERE r.id = ?2)"
    )))
    .bind(user.id)
    .bind(id)
    .fetch_one(pool)
    .await?)
}

/// Whether `user`'s requests for music are approved at once.
pub(crate) async fn music_goes_through(pool: &SqlitePool, user: &User) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users WHERE id = ?1 AND (is_admin = 1 OR requests_approved = 1))
             OR EXISTS (SELECT 1 FROM request_approvals WHERE user_id = ?1 AND service = 'music')",
    )
    .bind(user.id)
    .fetch_one(pool)
    .await
}

/// Keeps why request `id` couldn't be approved at once, to show on it while it waits.
pub(crate) async fn still_waits(
    pool: &SqlitePool,
    id: i64,
    refused: &Refused,
) -> anyhow::Result<()> {
    tracing::info!(request = id, why = %refused, "a request couldn't be approved at once");
    sqlx::query("UPDATE requests SET waits_because = ? WHERE id = ? AND state = 'requested'")
        .bind(refused.to_string())
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Someone, and the kinds their requests are approved at once for.
#[derive(Debug, PartialEq, Serialize)]
pub struct LetThrough {
    /// The user's id.
    pub id: i64,
    /// Their username.
    pub username: String,
    /// Whether they're an admin, whose requests always go through.
    pub is_admin: bool,
    /// Whether every kind goes through, kinds added later included.
    pub requests_approved: bool,
    /// The kinds that do, in [`SERVICES`]' order: all of them with `requests_approved`.
    pub approved_services: Vec<&'static str>,
}

/// Everyone, by username, with what's approved at once for them.
pub async fn everyone(pool: &SqlitePool) -> anyhow::Result<Vec<LetThrough>> {
    let users: Vec<(i64, String, bool, bool)> = sqlx::query_as(
        "SELECT id, username, is_admin, requests_approved FROM users ORDER BY username",
    )
    .fetch_all(pool)
    .await?;
    let some: Vec<(i64, String)> = sqlx::query_as("SELECT user_id, service FROM request_approvals")
        .fetch_all(pool)
        .await?;
    Ok(users
        .into_iter()
        .map(|(id, username, is_admin, approved)| {
            let all = is_admin || approved;
            let approved_services = SERVICES
                .into_iter()
                .filter(|s| all || some.iter().any(|(user, set)| *user == id && set == s))
                .collect();
            LetThrough {
                id,
                username,
                is_admin,
                requests_approved: all,
                approved_services,
            }
        })
        .collect())
}

/// Sets what's approved at once for a user: exactly `services`, where all of them is
/// everything. False when there's no such user.
pub async fn let_through(
    pool: &SqlitePool,
    user_id: i64,
    services: &[&'static str],
) -> anyhow::Result<bool> {
    let all = SERVICES.iter().all(|s| services.contains(s));
    let mut tx = crate::db::write(pool).await?;
    let changed = sqlx::query("UPDATE users SET requests_approved = ? WHERE id = ?")
        .bind(all)
        .bind(user_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if changed == 0 {
        return Ok(false);
    }
    sqlx::query("DELETE FROM request_approvals WHERE user_id = ?")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    if !all {
        for service in services {
            sqlx::query(
                "INSERT INTO request_approvals (user_id, service) VALUES (?, ?)
                 ON CONFLICT DO NOTHING",
            )
            .bind(user_id)
            .bind(service)
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    Ok(true)
}

#[cfg(test)]
mod tests;
