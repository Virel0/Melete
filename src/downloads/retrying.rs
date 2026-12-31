//! Trying a failed download again: a torrent that finished on the seedbox but whose copy home
//! stopped on something put right since is brought home again from there, without downloading
//! it again. One that failed on a judgement (not the title, nothing in it the viewers
//! understand), whose release is blocklisted for it, isn't.

use super::*;

/// Why a download can't be tried again.
#[derive(Debug, PartialEq, Eq)]
pub enum NotRetried {
    NotFound,
    /// It hasn't failed; its state.
    NotFailed(String),
    /// A Soulseek download, which slskd's own retries see to.
    NotATorrent,
    /// It never finished downloading, so nothing of it is on the seedbox to bring home.
    NotFinished,
    /// Its release is blocklisted: judged not to be the title, or unsuitable, which trying again
    /// wouldn't change.
    Blocklisted,
    /// Deluge deleted what it downloaded, or no longer had it.
    Gone,
}

impl std::fmt::Display for NotRetried {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            NotRetried::NotFound => "no such download",
            NotRetried::NotFailed(_) => "only a failed download can be tried again",
            NotRetried::NotATorrent => {
                "only a torrent can be tried again; a Soulseek download is searched for again"
            }
            NotRetried::NotFinished => {
                "it never finished downloading, so there's nothing on the download server to bring home; \
                 search again instead"
            }
            NotRetried::Blocklisted => {
                "its release is blocklisted: it was judged not to be the title, or to have \
                 nothing in it its viewers understand, and trying again wouldn't change that"
            }
            NotRetried::Gone => {
                "what it downloaded is no longer on the download server; search again instead"
            }
        })
    }
}

/// A failed download that can be tried again: its torrent's hash, and whether Deluge should
/// still have it (false once it was removed there with its files kept on the seedbox).
#[derive(Debug, PartialEq, Eq)]
pub struct Retryable {
    pub infohash: String,
    pub in_deluge: bool,
}

/// A download, as [`retryable`] reads it.
#[derive(sqlx::FromRow)]
struct Failed {
    source: String,
    state: String,
    infohash: Option<String>,
    finished: bool,
    blocklisted: bool,
    deluge_removed: Option<String>,
}

/// Whether download `id` can be tried again: a torrent that finished on the seedbox and then
/// failed, its release not blocklisted, its files not deleted there.
pub async fn retryable(
    pool: &SqlitePool,
    id: i64,
) -> anyhow::Result<Result<Retryable, NotRetried>> {
    let row: Option<Failed> = sqlx::query_as(
        "SELECT d.source, d.state, d.infohash, d.completed_at IS NOT NULL AS finished,
                EXISTS (SELECT 1 FROM blocklist b
                        WHERE lower(b.title) = lower(d.title)
                           OR (b.infohash IS NOT NULL AND b.infohash = lower(d.infohash)))
                    AS blocklisted,
                d.deluge_removed
         FROM downloads d WHERE d.id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let Some(row) = row else {
        return Ok(Err(NotRetried::NotFound));
    };
    let infohash = match row.infohash {
        Some(hash) if row.source == "torrent" => hash,
        _ => return Ok(Err(NotRetried::NotATorrent)),
    };
    Ok(if row.state != "failed" {
        Err(NotRetried::NotFailed(row.state))
    } else if row.blocklisted {
        Err(NotRetried::Blocklisted)
    } else if !row.finished {
        Err(NotRetried::NotFinished)
    } else if matches!(row.deluge_removed.as_deref(), Some("with_data" | "gone")) {
        Err(NotRetried::Gone)
    } else {
        Ok(Retryable {
            infohash,
            in_deluge: row.deluge_removed.is_none(),
        })
    })
}

/// Records where Deluge has a failed download's files now, before it's tried again: moved or
/// renamed there since it failed, they'd be looked for where they were. Nothing changes while
/// Deluge has less than all of it, is still moving it, or doesn't name its files.
pub async fn found_again(
    pool: &SqlitePool,
    id: i64,
    status: &deluge::Status,
) -> anyhow::Result<()> {
    if !status.is_finished || status.state == "Moving" || status.files.is_empty() {
        return Ok(());
    }
    sqlx::query(
        "UPDATE downloads SET save_path = ?, name = ?, files = ?
         WHERE id = ? AND state = 'failed' AND source = 'torrent'",
    )
    .bind(&status.save_path)
    .bind(&status.name)
    .bind(serde_json::to_string(&status.files)?)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// What a download tried again says until its copy home starts.
pub const TRYING_AGAIN: &str = "trying again: waiting to be copied home";

/// Hands a download [`retryable`] allowed back to the transfer, if it's still failed: its
/// tries counted from none again. False when it moved on meanwhile.
pub async fn retry(pool: &SqlitePool, id: i64) -> anyhow::Result<bool> {
    let done = sqlx::query(
        "UPDATE downloads SET state = 'completed', attempts = 0, next_attempt_at = NULL,
             message = ?, updated_at = ?
         WHERE id = ? AND state = 'failed' AND source = 'torrent'",
    )
    .bind(TRYING_AGAIN)
    .bind(unix_now())
    .bind(id)
    .execute(pool)
    .await?;
    Ok(done.rows_affected() == 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_torrent_moved_in_deluge_is_fetched_from_where_it_is_now() {
        let pool = crate::db::open_in_memory().await;
        sqlx::query(
            "INSERT INTO downloads (id, infohash, title, decision, state, save_path, name, files,
                 added_at, updated_at, completed_at)
             VALUES (1, 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', 'X', '{}', 'failed', '/old',
                 'X', '[]', 0, 0, 5)",
        )
        .execute(&pool)
        .await
        .unwrap();
        let status = |state: &str, finished: bool| -> deluge::Status {
            let mut status = deluge::testing::status("X", state, 100.0, finished);
            status["save_path"] = "/new".into();
            serde_json::from_value(status).unwrap()
        };
        for (state, finished, path) in [
            ("Downloading", false, "/old"),
            ("Moving", true, "/old"),
            ("Seeding", true, "/new"),
        ] {
            found_again(&pool, 1, &status(state, finished))
                .await
                .unwrap();
            let now: String = sqlx::query_scalar("SELECT save_path FROM downloads")
                .fetch_one(&pool)
                .await
                .unwrap();
            assert_eq!(now, path, "{state}");
        }
    }
}
