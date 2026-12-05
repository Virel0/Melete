//! Guests of a watch party: someone with no account, let in to one party and nothing else.
//! Anyone in a party may make an invite link; each lets in as many guests as its maker chose
//! (1 to 5), once each, within a day, and gives each a pass for that party alone. A guest plays, pauses and seeks like anyone in it,
//! never changes what plays, and sees the title, the other guests by the names they gave, and
//! the household members watching (how many devices, and who) by first name only, never a
//! whole username. A guest's pass ends with the party, when they leave, or when anyone in the
//! party sends them away.

use serde_json::{Value, json};
use sqlx::SqlitePool;

use sha2::{Digest, Sha256};

use super::{Refused, host_for};
use crate::auth::{random_token, token_hash};
use crate::db::now_ms;

/// An invite link's secret begins so; a guest's pass so.
pub const INVITE_PREFIX: &str = "mpi_";
pub const PASS_PREFIX: &str = "mpg_";
/// How long an invite stays good, unused.
const INVITE_MS: i64 = 24 * 3600 * 1000;
/// The longest name a guest may give.
const NAME_CHARS: usize = 40;
/// The most people one link lets in.
pub const MOST_ADMITTED: i64 = 5;

/// A guest, by their pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guest {
    pub id: i64,
    pub party_id: i64,
    pub name: String,
}

/// Makes an invite to party `id` for the device in it, letting one guest in; its secret (shown
/// once) and when it stops being good.
pub async fn invite(
    pool: &SqlitePool,
    who: (i64, i64),
    id: i64,
) -> anyhow::Result<Result<(String, i64), Refused>> {
    invite_for(pool, who, id, 1).await
}

/// [`invite`], letting in up to `admits` guests (1 to [`MOST_ADMITTED`]).
pub async fn invite_for(
    pool: &SqlitePool,
    (user_id, token_id): (i64, i64),
    id: i64,
    admits: i64,
) -> anyhow::Result<Result<(String, i64), Refused>> {
    if !(1..=MOST_ADMITTED).contains(&admits) {
        return Ok(Err(Refused::Invalid(format!(
            "a link lets in 1 to {MOST_ADMITTED} people"
        ))));
    }
    if host_for(pool, token_id, id).await?.is_none() {
        return Ok(Err(Refused::NotFound));
    }
    let secret = random_token(INVITE_PREFIX)?;
    let expires_at = now_ms() + INVITE_MS;
    sqlx::query(
        "INSERT INTO watch_party_invites (party_id, invite_hash, created_by, created_at,
             expires_at, admits, lookup)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(token_hash(&secret))
    .bind(user_id)
    .bind(now_ms())
    .bind(expires_at)
    .bind(admits)
    .bind(lookup(&secret))
    .execute(pool)
    .await?;
    Ok(Ok((secret, expires_at)))
}

/// What an invite link's address names its invite by (`/g/<lookup>#/guest/<secret>`): a hash of
/// its secret, which lets no one in, so the server can tell whether the link still opens while
/// the secret stays after `#`, never sent.
pub fn lookup(secret: &str) -> String {
    let digest = Sha256::digest(format!("watch party link {secret}"));
    digest[..16].iter().map(|b| format!("{b:02x}")).collect()
}

/// The link with the path and fragment guests open it by.
pub fn link_path(secret: &str) -> String {
    format!("/g/{}#/guest/{secret}", lookup(secret))
}

/// The invite a link's address names, while the link still opens: its hash, whether it can let
/// someone in, and whether a guest it let in is still in its party. None when neither.
pub async fn link_opens(
    pool: &SqlitePool,
    lookup: &str,
) -> sqlx::Result<Option<(Vec<u8>, bool, bool)>> {
    super::tidy(pool).await?;
    sqlx::query_as(
        "SELECT invite_hash, open, guest_in FROM (
             SELECT i.invite_hash, i.expires_at > ?2 AND i.admitted < i.admits AS open,
                 EXISTS (SELECT 1 FROM watch_party_guests g WHERE g.invite_id = i.id) AS guest_in
             FROM watch_party_invites i WHERE i.lookup = ?1)
         WHERE open OR guest_in",
    )
    .bind(lookup)
    .bind(now_ms())
    .fetch_optional(pool)
    .await
}

/// A name as a guest gives it: trimmed, without control characters, 1 to 40 characters, and
/// something in it that shows ([`crate::party::shows`]).
fn clean_name(name: &str) -> Option<String> {
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    (crate::party::shows(&name) && name.chars().count() <= NAME_CHARS).then_some(name)
}

/// Lets a guest in with an invite's secret, using up one of the people it lets in: their pass
/// and who they are. None for an invite that's unknown, used up or past its day.
pub async fn accept(
    pool: &SqlitePool,
    secret: &str,
    name: &str,
) -> anyhow::Result<Result<(String, Guest), Refused>> {
    let Some(name) = clean_name(name) else {
        return Ok(Err(Refused::Invalid(format!(
            "a name is 1 to {NAME_CHARS} letters, to show the others"
        ))));
    };
    super::tidy(pool).await?;
    let pass = random_token(PASS_PREFIX)?;
    let mut tx = crate::db::write(pool).await?;
    // Counted and checked at once, so no more come in on one link than it lets in.
    let taken: Option<(i64, i64, Option<i64>)> = sqlx::query_as(
        "UPDATE watch_party_invites SET admitted = admitted + 1
         WHERE invite_hash = ? AND expires_at > ? AND admitted < admits
         RETURNING id, party_id, created_by",
    )
    .bind(token_hash(secret))
    .bind(now_ms())
    .fetch_optional(&mut *tx)
    .await?;
    let Some((invite_id, party_id, invited_by)) = taken else {
        return Ok(Err(Refused::NotFound));
    };
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO watch_party_guests (party_id, name, pass_hash, invited_by, joined_at,
             invite_id)
         VALUES (?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(party_id)
    .bind(&name)
    .bind(token_hash(&pass))
    .bind(invited_by)
    .bind(now_ms())
    .bind(invite_id)
    .fetch_one(&mut *tx)
    .await?;
    // An id used before, by a guest who went, is this guest's now.
    sqlx::query("DELETE FROM watch_party_guests_gone WHERE guest_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    tracing::info!(party = party_id, guest = id, "a guest joined a watch party");
    Ok(Ok((pass, Guest { id, party_id, name })))
}

/// The guest a pass belongs to, while their party lasts.
pub async fn by_pass(pool: &SqlitePool, pass: &str) -> sqlx::Result<Option<Guest>> {
    if !pass.starts_with(PASS_PREFIX) {
        return Ok(None);
    }
    super::tidy(pool).await?;
    let found: Option<(i64, i64, String)> =
        sqlx::query_as("SELECT id, party_id, name FROM watch_party_guests WHERE pass_hash = ?")
            .bind(token_hash(pass))
            .fetch_optional(pool)
            .await?;
    Ok(found.map(|(id, party_id, name)| Guest { id, party_id, name }))
}

/// Whether the guest is still in their party.
pub async fn still_in(pool: &SqlitePool, guest_id: i64) -> sqlx::Result<bool> {
    super::tidy(pool).await?;
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM watch_party_guests WHERE id = ?)")
        .bind(guest_id)
        .fetch_one(pool)
        .await
}

/// Takes back the invite hashed as `invite_hash`: it lets no one else in.
pub async fn withdraw(pool: &SqlitePool, invite_hash: &[u8]) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM watch_party_invites WHERE invite_hash = ?")
        .bind(invite_hash)
        .execute(pool)
        .await?;
    Ok(())
}

/// Whether the invite hashed as `invite_hash` lets anyone else in, is good, and its party still
/// going.
pub async fn invite_open(pool: &SqlitePool, invite_hash: &[u8]) -> sqlx::Result<bool> {
    super::tidy(pool).await?;
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM watch_party_invites
             WHERE invite_hash = ? AND expires_at > ? AND admitted < admits)",
    )
    .bind(invite_hash)
    .bind(now_ms())
    .fetch_one(pool)
    .await
}

/// Who let a guest in, while they may still play `file_id`: they're in their party, it
/// plays that file, and it's still going (someone of the household is in it, and it changed
/// within the day); checked as is, without waiting for ended parties to be cleared away. Who
/// let them in must still be able to see the file too, which the caller checks.
pub async fn sees(pool: &SqlitePool, guest_id: i64, file_id: i64) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar(
        "SELECT g.invited_by FROM watch_party_guests g
         JOIN watch_parties p ON p.id = g.party_id
         WHERE g.id = ? AND p.file_id = ? AND p.updated_at >= ? AND g.invited_by IS NOT NULL
           AND EXISTS (SELECT 1 FROM watch_party_members m WHERE m.party_id = p.id)",
    )
    .bind(guest_id)
    .bind(file_id)
    .bind(now_ms() - super::IDLE_MS)
    .fetch_optional(pool)
    .await
    .map(Option::flatten)
}

/// Plays, pauses or seeks the guest's party, made against `version`; what plays stays.
pub async fn set(
    pool: &SqlitePool,
    guest: &Guest,
    version: i64,
    (position_ms, playing): (i64, bool),
) -> anyhow::Result<Result<(), Refused>> {
    if !(0..=super::MOST_POSITION_MS).contains(&position_ms) {
        return Ok(Err(Refused::Invalid(super::POSITION.into())));
    }
    let Some(before) = super::last_change::before(pool, guest.party_id).await? else {
        return Ok(Err(Refused::Stale));
    };
    let now = now_ms();
    let changed = sqlx::query(
        "UPDATE watch_parties SET position_ms = ?, position_at = ?, playing = ?, held = 0,
             version = version + 1, updated_at = ?
         WHERE id = ? AND version = ?",
    )
    .bind(position_ms)
    .bind(super::starts_at(now, playing, !before.playing))
    .bind(playing)
    .bind(now)
    .bind(guest.party_id)
    .bind(version)
    .execute(pool)
    .await?
    .rows_affected();
    if changed != 1 {
        return Ok(Err(Refused::Stale));
    }
    let made = (before.file_id, position_ms, playing);
    if let Some(kind) = super::last_change::kind(&before, made, now) {
        let by = super::last_change::By::Guest(guest.id, &guest.name);
        super::last_change::note(pool, guest.party_id, by, kind, now).await?;
    }
    if !before.playing && playing {
        super::up_next::resumed(pool, guest.party_id, before.position_at).await?;
    } else if before.playing && !playing {
        super::up_next::paused(pool, guest.party_id, before.position_at, now).await?;
    }
    super::waits::clear(pool, guest.party_id).await?;
    Ok(Ok(()))
}

/// Why a guest is no longer in their party, for their event stream's last word: `ended`,
/// `sent_away` or `left`. None while they're in it, or once it's been forgotten.
pub async fn gone_why(pool: &SqlitePool, guest_id: i64) -> sqlx::Result<Option<String>> {
    sqlx::query_scalar("SELECT reason FROM watch_party_guests_gone WHERE guest_id = ?")
        .bind(guest_id)
        .fetch_optional(pool)
        .await
}

/// Notes why a guest is going, before they go (a party that ends notes it for its guests).
async fn going(pool: &SqlitePool, guest_id: i64, reason: &str) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO watch_party_guests_gone (guest_id, party_id, reason, at)
         SELECT id, party_id, ?, ? FROM watch_party_guests WHERE id = ?
         ON CONFLICT (guest_id) DO UPDATE SET party_id = excluded.party_id,
             reason = excluded.reason, at = excluded.at",
    )
    .bind(reason)
    .bind(now_ms())
    .bind(guest_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// How long why a guest went is kept.
const GONE_FOR_MS: i64 = 3600 * 1000;

/// Forgets why guests went, an hour on.
pub(super) async fn forget_gone(pool: &SqlitePool) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM watch_party_guests_gone WHERE at < ?")
        .bind(now_ms() - GONE_FOR_MS)
        .execute(pool)
        .await?;
    Ok(())
}

/// The guest leaves; their pass and stream links end.
pub async fn leave(pool: &SqlitePool, guest_id: i64) -> sqlx::Result<()> {
    going(pool, guest_id, "left").await?;
    let party: Option<i64> =
        sqlx::query_scalar("DELETE FROM watch_party_guests WHERE id = ? RETURNING party_id")
            .bind(guest_id)
            .fetch_optional(pool)
            .await?;
    if let Some(party) = party {
        tracing::info!(party, guest = guest_id, "a guest left a watch party");
    }
    Ok(())
}

/// Sends a guest away from party `id`, for a device in it.
pub async fn send_away(
    pool: &SqlitePool,
    token_id: i64,
    id: i64,
    guest_id: i64,
) -> anyhow::Result<Result<(), Refused>> {
    if host_for(pool, token_id, id).await?.is_none() {
        return Ok(Err(Refused::NotFound));
    }
    let theirs: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM watch_party_guests WHERE id = ? AND party_id = ?)",
    )
    .bind(guest_id)
    .bind(id)
    .fetch_one(pool)
    .await?;
    if theirs {
        going(pool, guest_id, "sent_away").await?;
    }
    let gone = sqlx::query("DELETE FROM watch_party_guests WHERE id = ? AND party_id = ?")
        .bind(guest_id)
        .bind(id)
        .execute(pool)
        .await?
        .rows_affected();
    Ok(if gone == 1 {
        tracing::info!(
            party = id,
            guest = guest_id,
            device = token_id,
            "a guest was sent away from a watch party"
        );
        Ok(())
    } else {
        Err(Refused::NotFound)
    })
}

/// The party's guests, for those in it: `{id, name, link}` each, `link` the id of the invite
/// they came in through.
pub async fn of_party(pool: &SqlitePool, id: i64) -> sqlx::Result<Vec<Value>> {
    let guests: Vec<(i64, String, Option<i64>)> = sqlx::query_as(
        "SELECT id, name, invite_id FROM watch_party_guests WHERE party_id = ?
         ORDER BY joined_at, id",
    )
    .bind(id)
    .fetch_all(pool)
    .await?;
    Ok(guests
        .into_iter()
        .map(|(id, name, link)| json!({ "id": id, "name": name, "link": link }))
        .collect())
}

/// The party's invite links, for those in it, oldest first: who made each, how many it lets in
/// and has let in, and until when it's good. Never the secret, which was shown once.
pub async fn links_of(pool: &SqlitePool, id: i64) -> sqlx::Result<Vec<Value>> {
    let links: Vec<(i64, Option<String>, i64, i64, i64)> = sqlx::query_as(
        "SELECT i.id, u.username, i.admits, i.admitted, i.expires_at
         FROM watch_party_invites i LEFT JOIN users u ON u.id = i.created_by
         WHERE i.party_id = ? ORDER BY i.created_at, i.id",
    )
    .bind(id)
    .fetch_all(pool)
    .await?;
    let now = now_ms();
    Ok(links
        .into_iter()
        .map(|(id, by, admits, admitted, expires_at)| {
            json!({
                "id": id, "made_by": by, "admits": admits, "admitted": admitted,
                "expires_at": expires_at, "open": admitted < admits && expires_at > now,
            })
        })
        .collect())
}

#[derive(sqlx::FromRow)]
struct Seen {
    file_id: i64,
    position_ms: i64,
    position_at: i64,
    playing: bool,
    version: i64,
    guest_max_bitrate: Option<i64>,
    movie: Option<String>,
    series: Option<String>,
    season: Option<i64>,
    episode: Option<i64>,
    household: i64,
    held: bool,
}

/// The guest's party as they see it: what plays (its title), where and whether, the other
/// guests by name, how many of the household's devices are in it, and the household members in
/// it, those it waits for and whoever last changed it, by first name.
pub async fn view(pool: &SqlitePool, guest: &Guest) -> sqlx::Result<Option<Value>> {
    let viewer = super::last_change::Viewer::Guest(guest.id);
    let waits = super::waits::waits(pool, guest.party_id).await?;
    let waiting: Vec<String> = waits
        .iter()
        .map(|w| {
            if w.guest {
                w.name.clone()
            } else {
                super::waits::first_name(&w.name)
            }
        })
        .collect();
    let seen: Option<Seen> = sqlx::query_as(
        "SELECT p.file_id, p.position_ms, p.position_at, p.playing, p.version,
             p.guest_max_bitrate, m.parsed_title AS movie, s.parsed_title AS series, f.season,
             f.episode, p.held,
             (SELECT count(*) FROM watch_party_members WHERE party_id = p.id) AS household
         FROM watch_parties p JOIN media_files f ON f.id = p.file_id
         LEFT JOIN movies m ON m.id = f.movie_id LEFT JOIN series s ON s.id = f.series_id
         WHERE p.id = ?",
    )
    .bind(guest.party_id)
    .fetch_optional(pool)
    .await?;
    let Some(seen) = seen else { return Ok(None) };
    let title = super::up_next::title(seen.movie, seen.series, seen.season, seen.episode);
    // Each household member in it once, however many devices they're on, first in first.
    let members: Vec<String> = sqlx::query_scalar(
        "SELECT u.username FROM watch_party_members m
         JOIN tokens t ON t.id = m.token_id JOIN users u ON u.id = t.user_id
         WHERE m.party_id = ? GROUP BY u.id ORDER BY min(m.joined_at), u.id",
    )
    .bind(guest.party_id)
    .fetch_all(pool)
    .await?;
    let household_names: Vec<String> = members
        .iter()
        .map(|u| super::waits::first_name(u))
        .collect();
    let guests: Vec<Value> = of_party(pool, guest.party_id)
        .await?
        .into_iter()
        .map(|g| json!({ "name": g["name"], "you": g["id"] == guest.id }))
        .collect();
    Ok(Some(json!({
        "id": guest.party_id,
        "you": guest.name,
        "title": title,
        "file_id": seen.file_id,
        "position_ms": seen.position_ms,
        "position_at": seen.position_at,
        "playing": seen.playing,
        "version": seen.version,
        "max_bitrate": seen.guest_max_bitrate,
        "household": seen.household,
        "household_names": household_names,
        "held": seen.held,
        "waiting": waiting,
        "up_next": super::up_next::view(pool, guest.party_id, viewer).await?,
        "waits": super::waits::view(&waits, viewer),
        "last_change": super::last_change::view(pool, guest.party_id, viewer).await?,
        "guests": guests,
    })))
}

#[cfg(test)]
mod tests;
