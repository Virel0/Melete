//! What's asked for while MusicBrainz doesn't answer: an artist or album found on Deezer is
//! wanted by MusicBrainz's id, and MusicBrainz is often busy. So nobody has to ask again, it's
//! kept, looked up in the background until MusicBrainz answers, and then asked for as its asker
//! would have, with what they may do by then. One that can't be told for sure, or that
//! MusicBrainz hasn't answered about in [`KEPT_FOR`], stays listed for its asker, saying why.

use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use sqlx::SqlitePool;

use crate::auth::User;
use crate::db::unix_now;
use crate::deezer::{self, matching};
use crate::fulfil;
use crate::musicbrainz;
use crate::requests::{self, NewRequest, Refused, RequestView};

/// How long someone asking waits for MusicBrainz before it's looked up in the background.
pub const AT_ONCE: Duration = patience(15);
/// How long one look in the background may take, all its questions together.
const PATIENCE: Duration = patience(60);
/// How long after each try the next is, in seconds; the last goes on.
const AFTER: [i64; 5] = [30, 2 * 60, 5 * 60, 15 * 60, 3600];
/// How long MusicBrainz is asked for before it's given up.
const KEPT_FOR: i64 = 3 * 24 * 3600;
/// How many a user can have waiting.
const MOST: i64 = 100;
/// How often what's due is looked for.
const IDLE: Duration = Duration::from_secs(15);

/// So many seconds, or half of one in tests, whose MusicBrainz is busy for good.
const fn patience(seconds: u64) -> Duration {
    if cfg!(test) {
        Duration::from_millis(500)
    } else {
        Duration::from_secs(seconds)
    }
}

/// Who didn't answer, for something to be kept.
pub const MUSICBRAINZ: &str = "MusicBrainz";

/// Something asked for that's still being looked up, or was given up.
#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct LookedUp {
    /// Its id here; what it becomes has a request's.
    pub id: i64,
    /// "looking_up" or "given_up".
    pub state: String,
    /// "artist" or "album".
    pub kind: String,
    /// Deezer's id, as it was asked for by.
    pub deezer_id: i64,
    /// The album's title or artist's name, on Deezer.
    pub title: String,
    /// The album's artist.
    pub artist: Option<String>,
    /// When it was asked for.
    pub asked_at: i64,
    /// How often MusicBrainz has been asked.
    pub tries: i64,
    /// When it's asked next; None once given up.
    pub next_at: Option<i64>,
    /// Why it was given up.
    pub why: Option<String>,
}

const COLUMNS: &str = "id, iif(why IS NULL, 'looking_up', 'given_up') AS state, kind, deezer_id,
    title, artist, asked_at, tries, iif(why IS NULL, next_at, NULL) AS next_at, why";

/// `new`, found on Deezer, as it's asked for by MusicBrainz's id, with whatever asking for it as
/// `user` needs from MusicBrainz read already: asked right after as something a person waits for
/// ([`musicbrainz::for_someone`]), it then fails no more partway for MusicBrainz being busy.
/// Nothing is written.
///
/// # Errors
///
/// The inner [`Refused`] as [`matching::on_musicbrainz`] gives one, and when an artist or album
/// takes longer than `patience`; the outer when the database fails.
pub async fn find(
    pool: &SqlitePool,
    deezer: Option<&deezer::Client>,
    mb: Option<&musicbrainz::Client>,
    user: &User,
    new: NewRequest,
    patience: Duration,
) -> anyhow::Result<Result<NewRequest, Refused>> {
    // A song has its own limit, and is asked for by name past it.
    if new.kind == "song" {
        return Ok(matching::on_musicbrainz(deezer, mb, new).await);
    }
    let approved = requests::music_goes_through(pool, user).await?;
    let looking = async {
        let new = matching::on_musicbrainz(deezer, mb, new).await?;
        match (mb, &new.mb_artist_id, &new.mb_release_group_id) {
            (Some(mb), Some(artist), _) => {
                answered(mb.artist(artist).await)?;
                if approved {
                    answered(mb.artist_albums(artist).await)?;
                }
            }
            (Some(mb), _, Some(album)) => answered(mb.release_group(album).await)?,
            _ => {}
        }
        Ok(new)
    };
    let found = tokio::time::timeout(patience, musicbrainz::for_someone(looking)).await;
    Ok(found.unwrap_or(Err(Refused::Outside(MUSICBRAINZ))))
}

/// Whether MusicBrainz answered; that it has no such thing is an answer, for asking to refuse.
fn answered<T>(found: Result<T, musicbrainz::Error>) -> Result<(), Refused> {
    match found {
        Ok(_) | Err(musicbrainz::Error::NotFound) => Ok(()),
        Err(err) => {
            tracing::warn!(error = %err, "reading what's asked for from MusicBrainz failed");
            Err(Refused::Outside(MUSICBRAINZ))
        }
    }
}

/// Asks for `new` as `user`, and when that approves it, starts fetching it, unless it says to
/// wait.
///
/// # Errors
///
/// The inner [`Refused`] as [`requests::create`] gives one; the outer when the database fails.
pub async fn ask(
    pool: &SqlitePool,
    mb: Option<&musicbrainz::Client>,
    sources: &fulfil::Sources,
    user: &User,
    new: NewRequest,
) -> anyhow::Result<Result<RequestView, Refused>> {
    let searches_now = new.choice().searches_now();
    let asked = requests::create(pool, sources.tmdb.as_deref(), mb, user, new).await?;
    let Ok(mut view) = asked else {
        return Ok(asked);
    };
    // Approved at once by the requester's standing, or a season of a series wanted already
    // (now monitored): fetched now, as an admin's approval is, unless an admin said to wait.
    if view.state == "approved"
        && (view.decided_by.is_some() || view.season.is_some())
        && searches_now
    {
        fulfil::start(pool, sources, view.id);
        view.search_started = true;
    }
    Ok(Ok(view))
}

/// Keeps `new`, an artist or album found on Deezer and called `title` (by `artist`) there, to
/// look up again; one kept already starts over.
///
/// # Errors
///
/// The inner [`Refused`] when the user has [`MOST`] waiting; the outer when the database fails.
pub async fn keep(
    pool: &SqlitePool,
    user: i64,
    new: &NewRequest,
    (title, artist): (String, Option<String>),
    now: i64,
) -> anyhow::Result<Result<LookedUp, Refused>> {
    let kept: Option<LookedUp> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "INSERT INTO asked_later (user_id, kind, deezer_id, title, artist, request, asked_at, next_at)
             SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8
             WHERE (SELECT count(*) FROM asked_later WHERE user_id = ?1
                        AND NOT (kind = ?2 AND deezer_id = ?3)) < ?9
         ON CONFLICT (user_id, kind, deezer_id) DO UPDATE SET request = excluded.request,
             asked_at = excluded.asked_at, tries = 1, next_at = excluded.next_at, why = NULL
         RETURNING {COLUMNS}"
    )))
    .bind(user)
    .bind(&new.kind)
    .bind(new.deezer_id)
    .bind(title)
    .bind(artist)
    .bind(serde_json::to_string(new)?)
    .bind(now)
    .bind(now + AFTER[0])
    .bind(MOST)
    .fetch_optional(pool)
    .await?;
    Ok(kept.ok_or_else(|| {
        Refused::Conflict(format!(
            "MusicBrainz didn't answer, and {MOST} things you asked for are listed as being looked up there or given up already; take some back first"
        ))
    }))
}

/// What a user asked for that's still being looked up or was given up, the newest first.
pub async fn list(pool: &SqlitePool, user: i64) -> sqlx::Result<Vec<LookedUp>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM asked_later WHERE user_id = ? ORDER BY asked_at DESC, id DESC"
    )))
    .bind(user)
    .fetch_all(pool)
    .await
}

/// Takes one of the user's back. Whether there was one.
pub async fn take_back(pool: &SqlitePool, id: i64, user: i64) -> sqlx::Result<bool> {
    let gone = sqlx::query("DELETE FROM asked_later WHERE id = ? AND user_id = ?")
        .bind(id)
        .bind(user)
        .execute(pool)
        .await?;
    Ok(gone.rows_affected() > 0)
}

/// Takes what `user` asked for by Deezer's id off the list: it's been asked for.
pub async fn asked(pool: &SqlitePool, user: i64, kind: &str, deezer_id: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM asked_later WHERE user_id = ? AND kind = ? AND deezer_id = ?")
        .bind(user)
        .bind(kind)
        .bind(deezer_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Looks up what's due for as long as the server runs, while finding music on Deezer is on.
pub async fn work(pool: SqlitePool, mb: Arc<musicbrainz::Client>, sources: fulfil::Sources) {
    let Some(deezer) = deezer::shared() else {
        return;
    };
    loop {
        match next(&pool, &deezer, &mb, &sources, unix_now()).await {
            Ok(true) => {}
            Ok(false) => tokio::time::sleep(IDLE).await,
            Err(err) => {
                tracing::warn!(
                    error = format!("{err:#}"),
                    "looking up what was asked for failed"
                );
                tokio::time::sleep(IDLE).await;
            }
        }
    }
}

/// One due, as it was asked for: asked for again meanwhile, it's another.
#[derive(sqlx::FromRow)]
struct Due {
    id: i64,
    request: String,
    asked_at: i64,
    #[sqlx(flatten)]
    user: Asker,
}

#[derive(Clone, sqlx::FromRow)]
struct Asker {
    user_id: i64,
    username: String,
    is_admin: bool,
}

impl From<Asker> for User {
    fn from(asker: Asker) -> Self {
        User {
            id: asker.user_id,
            username: asker.username,
            is_admin: asker.is_admin,
        }
    }
}

/// Looks up the one longest due, and asks for it or gives it up. Whether one was due.
async fn next(
    pool: &SqlitePool,
    deezer: &deezer::Client,
    mb: &Arc<musicbrainz::Client>,
    sources: &fulfil::Sources,
    now: i64,
) -> anyhow::Result<bool> {
    if !crate::settings::deezer_search(pool).await? {
        return Ok(false);
    }
    let due: Option<(i64, i64)> = sqlx::query_as(
        "SELECT id, tries FROM asked_later WHERE why IS NULL AND next_at <= ?
         ORDER BY next_at, id LIMIT 1",
    )
    .bind(now)
    .fetch_optional(pool)
    .await?;
    let Some((id, tries)) = due else {
        return Ok(false);
    };
    // Its next try is set first, so one that fails some other way isn't tried again at once.
    let after = AFTER[usize::try_from(tries)?.min(AFTER.len() - 1)];
    sqlx::query("UPDATE asked_later SET tries = tries + 1, next_at = ? WHERE id = ?")
        .bind(now + after)
        .bind(id)
        .execute(pool)
        .await?;
    let Some(due) = by_id(pool, id).await? else {
        return Ok(true);
    };
    let Ok(new) = serde_json::from_str(&due.request) else {
        due.give_up(pool, "it can't be read any more; ask for it again")
            .await?;
        return Ok(true);
    };
    let late = now - due.asked_at >= KEPT_FOR;
    let user = User::from(due.user.clone());
    // Someone is waiting for it, if not at this moment.
    match find(pool, Some(deezer), Some(mb), &user, new, PATIENCE).await? {
        Ok(new) => {
            // Asking is finished even when this work is stopped, as it is when settings change.
            let (pool, mb, sources) = (pool.clone(), mb.clone(), sources.clone());
            let asking = async move { due.ask(&pool, &mb, &sources, new).await };
            tokio::spawn(musicbrainz::for_someone(asking)).await??;
        }
        Err(Refused::Outside(which)) if late => {
            let why = format!("{which} didn't answer for three days; ask for it again");
            due.give_up(pool, &why).await?;
        }
        // Its next try is set.
        Err(Refused::Outside(_)) => {}
        Err(refused) => due.give_up(pool, &refused.to_string()).await?,
    }
    Ok(true)
}

/// What's still to be looked up under `id`, and who asked, as they are now.
async fn by_id(pool: &SqlitePool, id: i64) -> sqlx::Result<Option<Due>> {
    sqlx::query_as(
        "SELECT l.id, l.request, l.asked_at, l.user_id, u.username, u.is_admin
         FROM asked_later l JOIN users u ON u.id = l.user_id WHERE l.id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
}

impl Due {
    /// Asks for what it was found to be, `new`, unless it was taken back, asked for again
    /// (another choice, perhaps) or its asker removed while it was looked up; as its asker is
    /// now, who may be an admin no more.
    async fn ask(
        self,
        pool: &SqlitePool,
        mb: &musicbrainz::Client,
        sources: &fulfil::Sources,
        new: NewRequest,
    ) -> anyhow::Result<()> {
        let still = by_id(pool, self.id).await?;
        let same = |d: &Due| d.request == self.request && d.asked_at == self.asked_at;
        let Some(now) = still.filter(same) else {
            return Ok(());
        };
        match ask(pool, Some(mb), sources, &now.user.into(), new).await? {
            Ok(_) | Err(Refused::Already(_)) => {
                sqlx::query(
                    "DELETE FROM asked_later WHERE id = ? AND request = ? AND asked_at = ?",
                )
                .bind(self.id)
                .bind(&self.request)
                .bind(self.asked_at)
                .execute(pool)
                .await?;
            }
            Err(refused) => self.give_up(pool, &refused.to_string()).await?,
        }
        Ok(())
    }

    async fn give_up(&self, pool: &SqlitePool, why: &str) -> sqlx::Result<()> {
        sqlx::query("UPDATE asked_later SET why = ? WHERE id = ? AND request = ? AND asked_at = ?")
            .bind(why)
            .bind(self.id)
            .bind(&self.request)
            .bind(self.asked_at)
            .execute(pool)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
