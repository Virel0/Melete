//! Watch parties that last. A party has a name ("Friday anime"), the household member who made
//! it, the household members it's listed for, and its own history: where it got to in each film
//! and episode it has watched together, kept apart from each member's own. So two people
//! watching a series over several evenings come back to where they got to together, whoever
//! watched ahead alone in between.
//!
//! Only who made a party renames or deletes it, or turns its "Skip filler" on or off. Deleting it removes its history, never anyone's
//! own. The times a party is open, with what plays and who's in, are `crate::watch_party`'s.

use sqlx::SqlitePool;

use crate::db::now_ms;

pub mod history;
pub mod sessions;

/// Why a party couldn't be changed.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// No such party, or not one listed for this member.
    NotFound,
    /// Only who made the party may do that.
    NotOwner,
    Invalid(&'static str),
}

/// The longest name a party can have, in characters.
pub const NAME_MAX: usize = 60;

/// A name as typed: trimmed, 1 to [`NAME_MAX`] characters, no control characters, and
/// something in it that [`shows`].
pub fn clean_name(name: &str) -> Result<String, Refused> {
    let name = name.trim();
    if !shows(name) || name.chars().count() > NAME_MAX || name.chars().any(char::is_control) {
        return Err(Refused::Invalid(
            "a party's name is 1 to 60 characters, with no control characters",
        ));
    }
    Ok(name.to_owned())
}

/// Whether a name shows anything: has a character that isn't whitespace, a control character
/// or an invisible one (zero-width spaces and joiners, direction marks, variation selectors,
/// Hangul fillers, tags and the like), which alone would show a blank.
pub fn shows(name: &str) -> bool {
    name.chars().any(|c| {
        !c.is_whitespace()
            && !c.is_control()
            && !matches!(c,
                '\u{AD}' | '\u{34F}' | '\u{61C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}'
                | '\u{17B5}' | '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{2800}' | '\u{3164}'
                | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}' | '\u{FFA0}' | '\u{1BCA0}'..='\u{1BCA3}'
                | '\u{1D173}'..='\u{1D17A}' | '\u{E0000}'..='\u{E0FFF}')
    })
}

/// A party as its list shows it.
#[derive(Debug, sqlx::FromRow)]
pub struct Party {
    pub id: i64,
    pub name: String,
    pub owner_user_id: i64,
    /// Who made it.
    pub owner: String,
    /// Unix milliseconds.
    pub created_at: i64,
    pub updated_at: i64,
    /// When it last watched anything together, in Unix seconds; None before it has.
    pub last_watched_at: Option<i64>,
    /// Whether its "next up" passes over filler; set by who made it.
    pub skip_filler: bool,
}

/// Makes a party named `name`, made by `user_id` and listed for them.
pub async fn create(
    pool: &SqlitePool,
    user_id: i64,
    name: &str,
) -> anyhow::Result<Result<i64, Refused>> {
    let name = match clean_name(name) {
        Ok(name) => name,
        Err(refused) => return Ok(Err(refused)),
    };
    let now = now_ms();
    let mut tx = crate::db::write(pool).await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO parties (name, owner_user_id, created_at, updated_at) VALUES (?, ?, ?, ?)
         RETURNING id",
    )
    .bind(&name)
    .bind(user_id)
    .bind(now)
    .bind(now)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO party_people (party_id, user_id, added_at) VALUES (?, ?, ?)")
        .bind(id)
        .bind(user_id)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    tracing::info!(party = id, user = user_id, "watch party made");
    Ok(Ok(id))
}

const PARTY_COLUMNS: &str = "p.id, p.name, p.owner_user_id, u.username AS owner, p.created_at,
     p.updated_at, (SELECT max(h.updated_at) FROM party_progress h WHERE h.party_id = p.id)
     AS last_watched_at, p.skip_filler";

/// The parties listed for `user_id`, the one watched or changed most recently first.
pub async fn list(pool: &SqlitePool, user_id: i64) -> sqlx::Result<Vec<Party>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT * FROM (
             SELECT {PARTY_COLUMNS}
             FROM parties p
             JOIN party_people m ON m.party_id = p.id AND m.user_id = ?
             JOIN users u ON u.id = p.owner_user_id
         )
         ORDER BY max(updated_at, COALESCE(last_watched_at, 0) * 1000) DESC, id DESC"
    )))
    .bind(user_id)
    .fetch_all(pool)
    .await
}

/// Party `id`, when it's listed for `user_id`.
pub async fn one(pool: &SqlitePool, user_id: i64, id: i64) -> sqlx::Result<Option<Party>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {PARTY_COLUMNS}
         FROM parties p
         JOIN party_people m ON m.party_id = p.id AND m.user_id = ?
         JOIN users u ON u.id = p.owner_user_id
         WHERE p.id = ?"
    )))
    .bind(user_id)
    .bind(id)
    .fetch_optional(pool)
    .await
}

/// The household members party `id` is listed for, as (user id, username), who made it first.
pub async fn people(pool: &SqlitePool, id: i64) -> sqlx::Result<Vec<(i64, String)>> {
    sqlx::query_as(
        "SELECT u.id, u.username FROM party_people m
         JOIN parties p ON p.id = m.party_id
         JOIN users u ON u.id = m.user_id
         WHERE m.party_id = ?
         ORDER BY u.id != p.owner_user_id, m.added_at, u.id",
    )
    .bind(id)
    .fetch_all(pool)
    .await
}

/// The party, when it's listed for `user_id` and they made it.
async fn owned(pool: &SqlitePool, user_id: i64, id: i64) -> sqlx::Result<Result<(), Refused>> {
    Ok(match one(pool, user_id, id).await? {
        None => Err(Refused::NotFound),
        Some(party) if party.owner_user_id != user_id => Err(Refused::NotOwner),
        Some(_) => Ok(()),
    })
}

/// Renames party `id`, when `user_id` made it.
pub async fn rename(
    pool: &SqlitePool,
    user_id: i64,
    id: i64,
    name: &str,
) -> anyhow::Result<Result<(), Refused>> {
    let name = match clean_name(name) {
        Ok(name) => name,
        Err(refused) => return Ok(Err(refused)),
    };
    if let Err(refused) = owned(pool, user_id, id).await? {
        return Ok(Err(refused));
    }
    sqlx::query("UPDATE parties SET name = ?, updated_at = ? WHERE id = ?")
        .bind(&name)
        .bind(now_ms())
        .bind(id)
        .execute(pool)
        .await?;
    tracing::info!(party = id, user = user_id, "watch party renamed");
    Ok(Ok(()))
}

/// Turns party `id`'s "Skip filler" on or off, when `user_id` made it.
pub async fn set_skip_filler(
    pool: &SqlitePool,
    user_id: i64,
    id: i64,
    on: bool,
) -> anyhow::Result<Result<(), Refused>> {
    if let Err(refused) = owned(pool, user_id, id).await? {
        return Ok(Err(refused));
    }
    sqlx::query("UPDATE parties SET skip_filler = ?, updated_at = ? WHERE id = ?")
        .bind(on)
        .bind(now_ms())
        .bind(id)
        .execute(pool)
        .await?;
    tracing::info!(
        party = id,
        user = user_id,
        on,
        "watch party's skip filler set"
    );
    Ok(Ok(()))
}

/// Deletes party `id` and its history, when `user_id` made it. Each member's own history stays.
pub async fn delete(
    pool: &SqlitePool,
    user_id: i64,
    id: i64,
) -> anyhow::Result<Result<(), Refused>> {
    if let Err(refused) = owned(pool, user_id, id).await? {
        return Ok(Err(refused));
    }
    sqlx::query("DELETE FROM parties WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    tracing::info!(party = id, user = user_id, "watch party deleted");
    Ok(Ok(()))
}

#[cfg(test)]
mod tests;
