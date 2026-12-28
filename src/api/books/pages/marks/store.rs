//! Keeping marks: which change to one wins, the order changes come in, and what's still kept of
//! those deleted.

use sqlx::{SqliteConnection, SqlitePool};

use super::super::super::super::ApiError;
use super::super::super::super::auth::CurrentUser;
use super::super::SERVED;
use super::super::progress::AHEAD_MS;
use super::{
    Changes, Colour, Content, Cursor, Kept, Kind, Mark, NOT_FOUND, Outcome, Point, Status,
    StatusCode,
};

/// Most marks a person has in one edition, and in all.
pub(in crate::api::books) const MOST_IN_EDITION: i64 = 2_000;
pub(in crate::api::books) const MOST_MARKS: i64 = 20_000;
/// How long a deletion is kept, so that a device that's away hears of it: 180 days.
pub(in crate::api::books) const KEPT_DELETED_MS: i64 = 180 * 24 * 3600 * 1000;
/// Most deletions kept for a person: past it, the oldest are forgotten sooner.
pub(in crate::api::books) const MOST_DELETED: i64 = 20_000;

/// A mark as the database holds it.
#[derive(sqlx::FromRow)]
struct Row {
    id: String,
    edition_id: i64,
    kind: Option<Kind>,
    href: Option<String>,
    start_block: Option<i64>,
    start_offset: Option<i64>,
    end_block: Option<i64>,
    end_offset: Option<i64>,
    text: Option<String>,
    text_before: Option<String>,
    text_after: Option<String>,
    colour: Option<Colour>,
    note: Option<String>,
    updated_at: i64,
    ahead_at: Option<i64>,
    deleted: bool,
    seq: i64,
}

/// SQL: the columns a [`Row`] is read from.
const COLUMNS: &str = "id, edition_id, kind, href, start_block, start_offset, end_block,
    end_offset, text, text_before, text_after, colour, note, updated_at,
    ahead_at, deleted_at IS NOT NULL AS deleted, seq";

fn point(block: Option<i64>, offset: Option<i64>) -> Option<Point> {
    let (block, offset) = block.zip(offset)?;
    Some(Point { block, offset })
}

impl Row {
    /// What it holds; none once deleted.
    fn content(&self) -> Option<Content> {
        Some(Content {
            kind: self.kind?,
            href: self.href.clone()?,
            start: point(self.start_block, self.start_offset),
            end: point(self.end_block, self.end_offset),
            text: self.text.clone(),
            before: self.text_before.clone(),
            after: self.text_after.clone(),
            colour: self.colour,
            note: self.note.clone(),
        })
    }
}

impl From<Row> for Kept {
    fn from(row: Row) -> Self {
        Self {
            id: row.id,
            edition: row.edition_id.to_string(),
            updated: row.updated_at,
            deleted: row.deleted,
            kind: row.kind,
            href: row.href,
            start: point(row.start_block, row.start_offset),
            end: point(row.end_block, row.end_offset),
            text: row.text,
            before: row.text_before,
            after: row.text_after,
            colour: row.colour,
            note: row.note,
        }
    }
}

async fn row(tx: &mut SqliteConnection, user: i64, id: &str) -> sqlx::Result<Option<Row>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM book_marks WHERE user_id = ? AND id = ?"
    )))
    .bind(user)
    .bind(id)
    .fetch_optional(tx)
    .await
}

/// Keeps `marks` for `user` in one transaction, in the order given; those refused already stay
/// so. The write lock is held from the start, so changes are numbered in the order they're
/// saved, and a cursor never goes past one still to come.
pub(super) async fn keep(
    pool: &SqlitePool,
    user: i64,
    marks: Vec<Result<Mark, Outcome>>,
) -> Result<Vec<Outcome>, ApiError> {
    if marks.iter().all(Result::is_err) {
        return Ok(marks.into_iter().filter_map(Result::err).collect());
    }
    let now = crate::db::now_ms();
    let mut tx = crate::db::write(pool).await?;
    let mut results = Vec::with_capacity(marks.len());
    for mark in marks {
        results.push(match mark {
            Ok(mark) => {
                let id = mark.id.clone();
                match keep_one(&mut tx, user, mark, now).await? {
                    Ok((status, kept)) => Outcome {
                        id: Some(id),
                        status,
                        mark: Some(kept),
                        error: None,
                    },
                    Err(why) => Outcome::refused(Some(id), why),
                }
            }
            Err(outcome) => outcome,
        });
    }
    forget(&mut tx, user, now).await?;
    tx.commit().await?;
    Ok(results)
}

/// Keeps one mark unless a newer change to it is kept: the one kept now, or why it's refused.
async fn keep_one(
    tx: &mut SqliteConnection,
    user: i64,
    mark: Mark,
    now: i64,
) -> sqlx::Result<Result<(Status, Kept), (Status, &'static str)>> {
    let before = row(tx, user, &mark.id).await?;
    if !mark.seen && before.is_none() {
        return Ok(Err(NOT_FOUND));
    }
    let ahead = (mark.updated > now + AHEAD_MS).then_some(mark.updated);
    let updated = ahead.map_or(mark.updated, |_| now);
    if let Some(kept) = &before
        && kept.edition_id != mark.edition
    {
        return Ok(Err((
            Status::Invalid,
            "a mark stays in the book it was made in",
        )));
    }
    // A chapter gone since from the book's file doesn't stop a note there from being changed.
    let href = mark.content.as_ref().map(|c| c.href.as_str());
    if !mark.there && before.as_ref().and_then(|b| b.href.as_deref()) != href {
        return Ok(Err((
            Status::Invalid,
            "href isn't a chapter or page of this edition",
        )));
    }
    let live = before.as_ref().is_some_and(|b| !b.deleted);
    if let Some(kept) = before {
        let same = kept.content() == mark.content;
        if same && updated == kept.updated_at {
            return Ok(Ok((Status::Saved, kept.into())));
        }
        // Sent again by a device whose clock is ahead: "now" is later each time, so it's told by
        // the time it gave, whatever was changed since.
        if kept.ahead_at == Some(mark.updated) {
            let status = if same { Status::Saved } else { Status::Older };
            return Ok(Ok((status, kept.into())));
        }
        // Changed in the same millisecond on two devices, the first here stays, but for a
        // deletion.
        let deletes = mark.content.is_none() && !kept.deleted;
        if updated < kept.updated_at || (updated == kept.updated_at && !deletes) {
            return Ok(Ok((Status::Older, kept.into())));
        }
    }
    if !live
        && mark.content.is_some()
        && let Some(why) = full(tx, user, mark.edition).await?
    {
        return Ok(Err((Status::Full, why)));
    }
    let seq: i64 = sqlx::query_scalar(
        "INSERT INTO book_mark_orders (user_id, began_at, last) VALUES (?, ?, 1)
         ON CONFLICT (user_id) DO UPDATE SET last = last + 1 RETURNING last",
    )
    .bind(user)
    .bind(now)
    .fetch_one(&mut *tx)
    .await?;
    let kept = write(tx, user, mark, (updated, ahead), (now, seq)).await?;
    Ok(Ok((Status::Saved, kept.into())))
}

/// Why the person can't have another mark in `edition`, if they can't.
async fn full(
    tx: &mut SqliteConnection,
    user: i64,
    edition: i64,
) -> sqlx::Result<Option<&'static str>> {
    let (all, here): (i64, i64) = sqlx::query_as(
        "SELECT count(*), coalesce(sum(edition_id = ?), 0) FROM book_marks
         WHERE user_id = ? AND deleted_at IS NULL",
    )
    .bind(edition)
    .bind(user)
    .fetch_one(tx)
    .await?;
    Ok(if here >= MOST_IN_EDITION {
        Some("this book has 2,000 marks, the most it can")
    } else if all >= MOST_MARKS {
        Some("you have 20,000 marks, the most there can be")
    } else {
        None
    })
}

/// Writes `mark` in place of what's kept of it, changed at `updated` (or as its device said,
/// `ahead` of the server's clock) and numbered `seq`: a deletion, which came `now`, leaves none
/// of its words.
async fn write(
    tx: &mut SqliteConnection,
    user: i64,
    mark: Mark,
    (updated, ahead): (i64, Option<i64>),
    (now, seq): (i64, i64),
) -> sqlx::Result<Row> {
    let deleted = mark.content.is_none().then_some(now);
    let content = mark.content.as_ref();
    let start = content.and_then(|c| c.start);
    let end = content.and_then(|c| c.end);
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "INSERT INTO book_marks (user_id, id, edition_id, kind, href, start_block, start_offset,
             end_block, end_offset, text, text_before, text_after, colour, note, updated_at,
             ahead_at, deleted_at, seq)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (user_id, id) DO UPDATE SET
             kind = excluded.kind, href = excluded.href, start_block = excluded.start_block,
             start_offset = excluded.start_offset, end_block = excluded.end_block,
             end_offset = excluded.end_offset, text = excluded.text,
             text_before = excluded.text_before, text_after = excluded.text_after,
             colour = excluded.colour, note = excluded.note, updated_at = excluded.updated_at,
             ahead_at = coalesce(excluded.ahead_at, book_marks.ahead_at), deleted_at = excluded.deleted_at, seq = excluded.seq, away = 0
         RETURNING {COLUMNS}"
    )))
    .bind(user)
    .bind(&mark.id)
    .bind(mark.edition)
    .bind(content.map(|c| c.kind))
    .bind(content.map(|c| &c.href))
    .bind(start.map(|p| p.block))
    .bind(start.map(|p| p.offset))
    .bind(end.map(|p| p.block))
    .bind(end.map(|p| p.offset))
    .bind(content.and_then(|c| c.text.as_ref()))
    .bind(content.and_then(|c| c.before.as_ref()))
    .bind(content.and_then(|c| c.after.as_ref()))
    .bind(content.and_then(|c| c.colour))
    .bind(content.and_then(|c| c.note.as_ref()))
    .bind(updated)
    .bind(ahead)
    .bind(deleted)
    .bind(seq)
    .fetch_one(tx)
    .await
}

/// Forgets the person's deletions kept long enough, and the oldest past [`MOST_DELETED`], and
/// remembers how far, so a device that hadn't heard of them starts over.
async fn forget(tx: &mut SqliteConnection, user: i64, now: i64) -> sqlx::Result<()> {
    let upto: Option<i64> = sqlx::query_scalar(
        "SELECT max(seq) FROM (
             SELECT max(seq) AS seq FROM book_marks WHERE user_id = ?1 AND deleted_at < ?2
             UNION ALL
             SELECT * FROM (SELECT seq FROM book_marks
                 WHERE user_id = ?1 AND deleted_at IS NOT NULL
                 ORDER BY seq DESC LIMIT 1 OFFSET ?3))",
    )
    .bind(user)
    .bind(now - KEPT_DELETED_MS)
    .bind(MOST_DELETED)
    .fetch_one(&mut *tx)
    .await?;
    let Some(upto) = upto else {
        return Ok(());
    };
    sqlx::query("DELETE FROM book_marks WHERE user_id = ? AND deleted_at IS NOT NULL AND seq <= ?")
        .bind(user)
        .bind(upto)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE book_mark_orders SET forgotten = max(forgotten, ?) WHERE user_id = ?")
        .bind(upto)
        .bind(user)
        .execute(&mut *tx)
        .await?;
    Ok(())
}

/// SQL: whether the edition of the mark `m` is one `current` may read now.
fn seen(current: &CurrentUser) -> String {
    format!(
        "EXISTS (SELECT 1 FROM book_editions e JOIN libraries l ON l.id = e.library_id
             WHERE e.id = m.edition_id AND e.missing_since IS NULL AND e.drm = 0
               AND e.read_error IS NULL AND {SERVED} AND {})",
        current.access.edition_sql("e")
    )
}

/// The next `limit` changes to the person's marks after `since`, from the beginning without it.
/// Marks in editions out of their sight aren't given, and count as changed once back in it.
pub(super) async fn changes(
    pool: &SqlitePool,
    current: &CurrentUser,
    since: Option<Cursor>,
    limit: i64,
) -> Result<Changes, ApiError> {
    let seen = seen(current);
    let mut tx = pool.begin().await?;
    let moved: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT EXISTS (SELECT 1 FROM book_marks m
             WHERE m.user_id = ? AND m.deleted_at IS NULL AND m.away = {seen})"
    )))
    .bind(current.user.id)
    .fetch_one(&mut *tx)
    .await?;
    if moved {
        // Told again with the write lock: a transaction that has read can't always take it.
        tx.rollback().await?;
        tx = crate::db::write(pool).await?;
        settle(&mut tx, current.user.id, &seen).await?;
    }
    let answer = page(&mut tx, current.user.id, since, limit).await?;
    tx.commit().await?;
    Ok(answer)
}

/// Notes which of the person's marks are out of their sight, and numbers those back in it as
/// changes made now.
async fn settle(tx: &mut SqliteConnection, user: i64, seen: &str) -> sqlx::Result<()> {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE book_marks AS m SET away = 1
         WHERE m.user_id = ? AND m.deleted_at IS NULL AND m.away = 0 AND NOT {seen}"
    )))
    .bind(user)
    .execute(&mut *tx)
    .await?;
    let back = sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE book_marks SET away = 0, seq = back.seq
         FROM (SELECT m.id, (SELECT last FROM book_mark_orders WHERE user_id = ?1)
                   + row_number() OVER (ORDER BY m.seq) AS seq
               FROM book_marks m
               WHERE m.user_id = ?1 AND m.away = 1 AND {seen}) AS back
         WHERE book_marks.user_id = ?1 AND book_marks.id = back.id"
    )))
    .bind(user)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    sqlx::query("UPDATE book_mark_orders SET last = last + ? WHERE user_id = ?")
        .bind(i64::try_from(back).unwrap_or(i64::MAX))
        .bind(user)
        .execute(tx)
        .await?;
    Ok(())
}

/// One answer's worth of changes, once [`settle`] has nothing left to do.
async fn page(
    tx: &mut SqliteConnection,
    user: i64,
    since: Option<Cursor>,
    limit: i64,
) -> Result<Changes, ApiError> {
    let (order, last, forgotten): (i64, i64, i64) =
        sqlx::query_as("SELECT began_at, last, forgotten FROM book_mark_orders WHERE user_id = ?")
            .bind(user)
            .fetch_optional(&mut *tx)
            .await?
            .unwrap_or_default();
    // One starting from the beginning, or given nothing yet, has no mark deleted before now to
    // hear of.
    let since = since.filter(|c| c.seq > 0).unwrap_or(Cursor {
        order,
        seq: 0,
        from: forgotten,
    });
    let over = |reason, why| ApiError::reasoned(StatusCode::GONE, reason, why);
    if since.order != order || since.seq > last {
        return Err(over(
            "cursor_unknown",
            "the server has no such cursor: ask again without since, and send every mark you have",
        ));
    }
    if since.seq.max(since.from) < forgotten {
        return Err(over(
            "cursor_too_old",
            "some deletions since then are forgotten: ask again without since, and drop the marks that aren't there",
        ));
    }
    let mut rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM book_marks WHERE user_id = ? AND seq > ? AND away = 0
         ORDER BY seq LIMIT ?"
    )))
    .bind(user)
    .bind(since.seq)
    .bind(limit + 1)
    .fetch_all(tx)
    .await?;
    let limit = usize::try_from(limit)?;
    let more = rows.len() > limit;
    rows.truncate(limit);
    let seq = match rows.last() {
        Some(row) if more => row.seq,
        _ => last,
    };
    Ok(Changes {
        marks: rows.into_iter().map(Kept::from).collect(),
        cursor: Cursor {
            order,
            seq,
            from: since.from,
        }
        .write(),
        more,
    })
}
