//! The times a lasting party is open. Opening a party starts a session: a watch party
//! (`crate::watch_party`) that names it, picking up where the party's history says, or playing
//! what its maker chose. While it's open, what its household members watch in it moves the
//! party's history on as well as their own. Closing it, or everyone leaving, ends the session,
//! and its guests and their links with it; the party and its history stay for next time.

use sqlx::SqlitePool;

use super::{Refused, history};
use crate::access::Access;
use crate::watch_party::{self, State};

/// The session a party has open: its watch party's id and code, what it plays, and how many
/// household devices are in it.
#[derive(Debug, sqlx::FromRow)]
pub struct Session {
    pub id: i64,
    pub code: String,
    pub file_id: i64,
    pub devices: i64,
}

/// Party `party_id`'s open session, if any.
pub async fn of(pool: &SqlitePool, party_id: i64) -> sqlx::Result<Option<Session>> {
    sqlx::query_as(
        "SELECT p.id, p.code, p.file_id,
             (SELECT count(*) FROM watch_party_members m WHERE m.party_id = p.id) AS devices
         FROM watch_parties p WHERE p.party_id = ?",
    )
    .bind(party_id)
    .fetch_optional(pool)
    .await
}

/// Opens party `party_id` for its maker on the device `token_id`, playing `chosen` or else
/// paused where its history picks up (of what `access` sees), guests' streams held to
/// `guest_max_bitrate` when given. Already open, the device joins the session it has instead.
/// The session's watch party id.
pub async fn open(
    pool: &SqlitePool,
    (user_id, token_id): (i64, i64),
    party_id: i64,
    access: &Access,
    (chosen, guest_max_bitrate): (Option<State>, Option<i64>),
) -> anyhow::Result<Result<i64, Refused>> {
    match super::one(pool, user_id, party_id).await? {
        None => return Ok(Err(Refused::NotFound)),
        Some(party) if party.owner_user_id != user_id => return Ok(Err(Refused::NotOwner)),
        Some(_) => {}
    }
    // A session nobody is in any more, or idle for a day, has ended: not one to join.
    watch_party::tidy(pool).await?;
    if let Some(session) = of(pool, party_id).await? {
        return Ok(if join(pool, token_id, &session).await? {
            Ok(session.id)
        } else {
            Err(Refused::NotFound)
        });
    }
    let state = match chosen {
        Some(state) => state,
        None => match picked_up(pool, party_id, access).await? {
            Some(state) => state,
            None => {
                return Ok(Err(Refused::Invalid(
                    "the party hasn't watched anything yet: say what to play",
                )));
            }
        },
    };
    let who = (user_id, token_id);
    let started =
        match watch_party::start_in(pool, who, &state, guest_max_bitrate, Some(party_id)).await {
            Ok(started) => started,
            // Opened at the same moment elsewhere (a party has one session): join that one.
            Err(err) => match of(pool, party_id).await? {
                Some(session) if join(pool, token_id, &session).await? => Ok(session.id),
                _ => return Err(err),
            },
        };
    Ok(match started {
        Ok(id) => {
            tracing::info!(party = party_id, session = id, "watch party opened");
            Ok(id)
        }
        Err(watch_party::Refused::Invalid(_)) => Err(Refused::Invalid(
            "that's not a film's or episode's file in the library, or a cap of 0 or less",
        )),
        Err(_) => Err(Refused::NotFound),
    })
}

/// Party `party_id`'s open session, when it's listed for `user_id`: for them to join it, once
/// the caller has checked they may watch what it plays. None when it isn't theirs or isn't
/// open.
pub async fn session_for(
    pool: &SqlitePool,
    user_id: i64,
    party_id: i64,
) -> sqlx::Result<Option<Session>> {
    if super::one(pool, user_id, party_id).await?.is_none() {
        return Ok(None);
    }
    watch_party::tidy(pool).await?;
    of(pool, party_id).await
}

/// Puts the device in `session`; false when the session ended just now, before it could.
pub async fn join(pool: &SqlitePool, token_id: i64, session: &Session) -> sqlx::Result<bool> {
    match watch_party::join(pool, token_id, session.id).await {
        Ok(()) => Ok(true),
        Err(err) => {
            let still_open =
                sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM watch_parties WHERE id = ?)")
                    .bind(session.id)
                    .fetch_one(pool)
                    .await?;
            if still_open { Err(err) } else { Ok(false) }
        }
    }
}

/// Where party `party_id` picks up, paused: the first of its "next up".
async fn picked_up(
    pool: &SqlitePool,
    party_id: i64,
    access: &Access,
) -> sqlx::Result<Option<State>> {
    let place = history::up_next(pool, party_id, access, 1).await?;
    Ok(place.into_iter().next().map(|place| State {
        file_id: place.file_id,
        position_ms: (place.position_seconds * 1000.0) as i64,
        playing: false,
    }))
}

/// Closes party `party_id`'s open session for everyone, when `user_id` made the party.
pub async fn close(
    pool: &SqlitePool,
    user_id: i64,
    party_id: i64,
) -> anyhow::Result<Result<(), Refused>> {
    match super::one(pool, user_id, party_id).await? {
        None => return Ok(Err(Refused::NotFound)),
        Some(party) if party.owner_user_id != user_id => return Ok(Err(Refused::NotOwner)),
        Some(_) => {}
    }
    let closed = sqlx::query("DELETE FROM watch_parties WHERE party_id = ? RETURNING id")
        .bind(party_id)
        .fetch_optional(pool)
        .await?;
    if closed.is_none() {
        return Ok(Err(Refused::NotFound));
    }
    tracing::info!(party = party_id, user = user_id, "watch party closed");
    Ok(Ok(()))
}

/// The lasting party the device `token_id` is watching `file_id` with: its session plays that
/// file and the device is in it. None when it's watching alone, or in a session of no party.
pub async fn watching_together(
    pool: &SqlitePool,
    token_id: i64,
    file_id: i64,
) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar(
        "SELECT p.party_id FROM watch_parties p
         JOIN watch_party_members m ON m.party_id = p.id AND m.token_id = ?
         WHERE p.file_id = ? AND p.party_id IS NOT NULL",
    )
    .bind(token_id)
    .bind(file_id)
    .fetch_optional(pool)
    .await
    .map(Option::flatten)
}

#[cfg(test)]
mod tests;
