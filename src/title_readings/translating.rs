//! Music titles and names in a script other than Latin translated into English through the
//! household's LibreTranslate, in the background: off unless `MELETE_TITLE_TRANSLATION=on` with
//! LibreTranslate set up (`MELETE_LIBRETRANSLATE_URL`). What leaves the server: each such text
//! on its own, once (a name on many tracks is sent once), with the language asked for, to that
//! LibreTranslate and nowhere else; LibreTranslate works out the language it's in, as for
//! lyrics. One is sent at a time, a second apart. A failed one is tried again an hour later,
//! then later after each failure, up to a week, and the run stops there until its next turn.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use super::*;

/// Between one text sent and the next.
pub const PACE: Duration = Duration::from_secs(1);

/// How often the pass runs when nothing wakes it sooner (a scan does), for the failed to be
/// tried again.
const EVERY: Duration = Duration::from_secs(3600);

/// Texts sent between two looks at what's left, so what's translated is shown as it goes.
const ROUND: usize = 50;

/// After a first failure, a text is tried again an hour later, twice as long after each next,
/// a week at most.
const RETRY: i64 = 3600;
const RETRY_MOST: i64 = 7 * 24 * 3600;

/// How a pass went.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Texts LibreTranslate answered.
    pub translated: u64,
    /// Texts it failed on, to try again later.
    pub failed: u64,
}

/// What's kept for one text: its English once translated, else when it may be tried again.
struct Kept {
    english: Option<String>,
    retry_at: Option<i64>,
}

/// Translates what's waiting, ROUND texts at a time with `pace` between them, filling in the
/// rows from what's kept between rounds; stops at the first failure, which is kept to try again
/// later. Then forgets what's kept for text no longer in the library.
///
/// # Errors
///
/// Fails when the database can't be read or written; a failed translation isn't an error.
pub async fn translate_pending(
    pool: &SqlitePool,
    client: &libretranslate::Client,
    pace: Duration,
    now: i64,
) -> sqlx::Result<Report> {
    let mut report = Report::default();
    let mut sent = false;
    'rounds: loop {
        let waiting = settle(pool, now).await?;
        if waiting.is_empty() {
            break;
        }
        for text in waiting.into_iter().take(ROUND) {
            if sent {
                tokio::time::sleep(pace).await;
            }
            sent = true;
            match client.translate(std::slice::from_ref(&text), "en").await {
                Ok(answer) => {
                    let english = answer.into_iter().next().unwrap_or_default();
                    keep(pool, &text, &english, now).await?;
                    report.translated += 1;
                }
                Err(err) => {
                    tracing::warn!(
                        error = format!("{err:#}"),
                        "translating a music title failed"
                    );
                    failed(pool, &text, now).await?;
                    report.failed += 1;
                    settle(pool, now).await?;
                    break 'rounds;
                }
            }
        }
    }
    sqlx::query(
        "DELETE FROM music_title_translations WHERE source NOT IN (
             SELECT title FROM music_tracks
             UNION SELECT artist FROM music_tracks WHERE artist IS NOT NULL
             UNION SELECT title FROM music_albums UNION SELECT artist_name FROM music_albums
             UNION SELECT name FROM music_artists)",
    )
    .execute(pool)
    .await?;
    Ok(report)
}

/// Fills in each row's English not yet filled in: none for Latin text, what's kept for the
/// rest. Then the search keys. The texts still to send, those never sent first, then those due
/// to be tried again.
async fn settle(pool: &SqlitePool, now: i64) -> sqlx::Result<Vec<String>> {
    let mut waiting = Waiting::default();
    for table in TABLES {
        settle_table(pool, table, now, &mut waiting).await?;
    }
    rekey(pool).await?;
    let Waiting {
        mut fresh,
        mut again,
        ..
    } = waiting;
    fresh.append(&mut again);
    Ok(fresh)
}

/// The texts to send, each once: never sent, and due to be tried again.
#[derive(Default)]
struct Waiting {
    fresh: Vec<String>,
    again: Vec<String>,
    seen: HashSet<String>,
}

impl Waiting {
    fn add(&mut self, text: &str, sent_before: bool) {
        if self.seen.insert(text.to_owned()) {
            match sent_before {
                true => self.again.push(text.to_owned()),
                false => self.fresh.push(text.to_owned()),
            }
        }
    }
}

/// A row's texts and their English as it stands, by its id.
type Found = (i64, Vec<Option<String>>, Vec<Option<String>>);

async fn settle_table(
    pool: &SqlitePool,
    table: &Table,
    now: i64,
    waiting: &mut Waiting,
) -> sqlx::Result<()> {
    let fields = table.fields;
    let texts: Vec<&str> = fields.iter().map(|f| f.text).collect();
    let englishes: Vec<&str> = fields.iter().map(|f| f.english).collect();
    let unfilled: Vec<String> = englishes.iter().map(|e| format!("{e} IS NULL")).collect();
    let select = format!(
        "SELECT id, {}, {} FROM {} WHERE ({}) AND id > ? ORDER BY id LIMIT ?",
        texts.join(", "),
        englishes.join(", "),
        table.name,
        unfilled.join(" OR ")
    );
    let sets: Vec<String> = englishes
        .iter()
        .map(|e| format!("{e} = coalesce({e}, ?)"))
        .collect();
    let guards: Vec<String> = texts.iter().map(|t| format!("{t} IS ?")).collect();
    let update = format!(
        "UPDATE {} SET {}, reading_key = NULL WHERE id = ? AND {}",
        table.name,
        sets.join(", "),
        guards.join(" AND ")
    );
    let n = fields.len();
    let mut after = i64::MIN;
    loop {
        let rows = sqlx::query(sqlx::AssertSqlSafe(select.as_str()))
            .bind(after)
            .bind(BATCH)
            .fetch_all(pool)
            .await?;
        let Some(last) = rows.last() else { break };
        after = last.try_get(0)?;
        let mut found: Vec<Found> = Vec::new();
        for row in &rows {
            let text = (1..=n).map(|i| row.try_get(i)).collect::<Result<_, _>>()?;
            let english = (n + 1..=2 * n)
                .map(|i| row.try_get(i))
                .collect::<Result<_, _>>()?;
            found.push((row.try_get(0)?, text, english));
        }
        let kept = kept(
            pool,
            found.iter().flat_map(|(_, text, _)| text.iter().flatten()),
        )
        .await?;
        let mut tx = crate::db::write(pool).await?;
        for (id, text, english) in &found {
            let mut new: Vec<Option<String>> = Vec::new();
            for (text, english) in text.iter().zip(english) {
                new.push(match (text, english) {
                    (_, Some(_)) => None,
                    (Some(text), None) if non_latin(text) => match kept.get(text) {
                        Some(Kept {
                            english: Some(english),
                            ..
                        }) => Some(english.clone()),
                        Some(Kept { retry_at, .. }) => {
                            if retry_at.is_some_and(|at| at <= now) {
                                waiting.add(text, true);
                            }
                            None
                        }
                        None => {
                            waiting.add(text, false);
                            None
                        }
                    },
                    // Nothing to translate.
                    _ => Some(String::new()),
                });
            }
            if new.iter().all(Option::is_none) {
                continue;
            }
            let mut query = sqlx::query(sqlx::AssertSqlSafe(update.as_str()));
            for value in &new {
                query = query.bind(value);
            }
            query = query.bind(id);
            for t in text {
                query = query.bind(t);
            }
            query.execute(&mut *tx).await?;
        }
        tx.commit().await?;
        if (rows.len() as i64) < BATCH {
            break;
        }
    }
    Ok(())
}

/// What's kept for these texts, by text.
async fn kept<'a>(
    pool: &SqlitePool,
    texts: impl Iterator<Item = &'a String>,
) -> sqlx::Result<HashMap<String, Kept>> {
    let wanted: Vec<&String> = texts.filter(|t| non_latin(t)).collect();
    if wanted.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(String, Option<String>, Option<i64>)> = sqlx::query_as(
        "SELECT source, english, retry_at FROM music_title_translations
         WHERE source IN (SELECT value FROM json_each(?))",
    )
    .bind(serde_json::to_string(&wanted).unwrap_or_else(|_| "[]".into()))
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(source, english, retry_at)| (source, Kept { english, retry_at }))
        .collect())
}

/// Keeps LibreTranslate's English for `text`: none when it adds nothing (empty, or the text
/// itself back).
async fn keep(pool: &SqlitePool, text: &str, english: &str, now: i64) -> sqlx::Result<()> {
    let english = english.trim();
    let folded = crate::search_keys::fold(english);
    let english = match folded.is_empty() || folded == crate::search_keys::fold(text) {
        true => "",
        false => english,
    };
    sqlx::query(
        "INSERT INTO music_title_translations (source, english, failures, retry_at, translated_at)
             VALUES (?1, ?2, 0, NULL, ?3)
         ON CONFLICT (source) DO UPDATE SET english = excluded.english, failures = 0,
             retry_at = NULL, translated_at = excluded.translated_at",
    )
    .bind(text)
    .bind(english)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(())
}

/// Notes a failure for `text`, so it's tried again later: longer after each.
async fn failed(pool: &SqlitePool, text: &str, now: i64) -> sqlx::Result<()> {
    let before: i64 =
        sqlx::query_scalar("SELECT failures FROM music_title_translations WHERE source = ?")
            .bind(text)
            .fetch_optional(pool)
            .await?
            .unwrap_or(0);
    let wait = RETRY
        .saturating_mul(1_i64 << before.clamp(0, 20))
        .min(RETRY_MOST);
    sqlx::query(
        "INSERT INTO music_title_translations (source, english, failures, retry_at)
             VALUES (?1, NULL, ?2, ?3)
         ON CONFLICT (source) DO UPDATE SET english = NULL, translated_at = NULL,
             failures = excluded.failures, retry_at = excluded.retry_at",
    )
    .bind(text)
    .bind(before + 1)
    .bind(now + wait)
    .execute(pool)
    .await?;
    Ok(())
}

/// Translates what's waiting now, then after each scan and every hour, while it's on.
pub async fn run(pool: SqlitePool, client: Arc<libretranslate::Client>) {
    jobs::repeat_task(
        "title-translations",
        EVERY,
        &jobs::TITLE_TRANSLATIONS,
        || async {
            match translate_pending(&pool, &client, PACE, crate::db::unix_now()).await {
                Ok(report) if report == Report::default() => {}
                Ok(report) => tracing::info!(
                    translated = report.translated,
                    failed = report.failed,
                    "translated music titles"
                ),
                Err(err) => tracing::error!(
                    error = format!("{err:#}"),
                    "translating music titles stopped"
                ),
            }
        },
    )
    .await;
}

/// Clears every row's English, as translation being off means, keeping what LibreTranslate
/// answered so turning it on again sends nothing already sent. How many rows had English.
///
/// # Errors
///
/// Fails when the database can't be written.
pub async fn forget(pool: &SqlitePool) -> sqlx::Result<u64> {
    clear(pool, |f| f.english).await
}

/// [`forget`], logged: run while translation is off, at startup and whenever the settings are
/// saved.
pub async fn forget_while_off(pool: SqlitePool) {
    match forget(&pool).await {
        Ok(0) => {}
        Ok(forgotten) => tracing::info!(forgotten, "title translation is off; cleared it"),
        Err(err) => tracing::warn!(
            error = format!("{err:#}"),
            "couldn't clear music titles' English"
        ),
    }
}
