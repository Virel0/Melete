//! Saving a scan of a books, comics or audiobooks library: editions, works, people, pages,
//! chapters and parts, and the editions gone missing, in one transaction.

use super::*;

/// Saves a scan in one transaction: editions read or seen, works, people, pages, and the
/// editions gone missing.
pub(super) async fn store(
    pool: &SqlitePool,
    library: &Library,
    found: &[Found],
    mut read: HashMap<String, Read>,
    (skipped, ignored): (usize, &[String]),
) -> anyhow::Result<ScanReport> {
    let now = unix_seconds(Some(SystemTime::now()));
    let mut tx = crate::db::write(pool).await?;
    let generation: i64 = sqlx::query_scalar(
        "UPDATE libraries SET scan_generation = scan_generation + 1, last_scan_at = ?
         WHERE id = ? RETURNING scan_generation",
    )
    .bind(now)
    .bind(library.id)
    .fetch_one(&mut *tx)
    .await?;
    let mut report = ScanReport {
        skipped,
        ..ScanReport::default()
    };
    for edition in found {
        report.files += 1;
        let first_seen = match read.remove(&edition.rel_path) {
            Some(one) => save(&mut tx, library, edition, &one, generation).await?,
            None => {
                sqlx::query(
                    "UPDATE book_editions SET seen_generation = ?, missing_since = NULL
                     WHERE library_id = ? AND rel_path = ?",
                )
                .bind(generation)
                .bind(library.id)
                .bind(&edition.rel_path)
                .execute(&mut *tx)
                .await?;
                continue;
            }
        };
        if first_seen == generation {
            report.added += 1;
        }
    }
    crate::library::walk::keep_ignored(
        &mut tx,
        "book_editions",
        "rel_path",
        (library.id, generation),
        ignored,
    )
    .await?;
    let (tables, at) = (["book_editions"], (generation, now));
    crate::library::vanished::keep(&mut tx, library, at, &tables, report.added).await?;
    report.newly_missing = sqlx::query(
        "UPDATE book_editions SET missing_since = ?
         WHERE library_id = ? AND seen_generation < ? AND missing_since IS NULL",
    )
    .bind(now)
    .bind(library.id)
    .bind(generation)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    let unread: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM book_editions
         WHERE library_id = ? AND missing_since IS NULL AND read_error IS NOT NULL",
    )
    .bind(library.id)
    .fetch_one(&mut *tx)
    .await?;
    report.unparsed = usize::try_from(unread)?;
    tx.commit().await?;
    Ok(report)
}

/// Saves one edition read in this scan with its work, people, pages and chapters; returns the
/// generation it was first seen in.
async fn save(
    tx: &mut SqliteConnection,
    library: &Library,
    edition: &Found,
    read: &Read,
    generation: i64,
) -> anyhow::Result<i64> {
    let work = save_work(tx, library, edition, read).await?;
    let (id, first_seen): (i64, i64) = sqlx::query_as(
        "INSERT INTO book_editions (library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, read_error, drm, work_id, title,
             language, isbn, publisher, published, description, subjects, reading_direction,
             age_rating, pages, cover, duration_seconds)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (library_id, rel_path) DO UPDATE SET
             format = excluded.format, size = excluded.size, modified_at = excluded.modified_at,
             seen_generation = excluded.seen_generation, missing_since = NULL,
             read_version = excluded.read_version, read_error = excluded.read_error,
             drm = excluded.drm, work_id = excluded.work_id, title = excluded.title,
             language = excluded.language, isbn = excluded.isbn, publisher = excluded.publisher,
             published = excluded.published, description = excluded.description,
             subjects = excluded.subjects, reading_direction = excluded.reading_direction,
             age_rating = excluded.age_rating, pages = excluded.pages, cover = excluded.cover,
             duration_seconds = excluded.duration_seconds
         RETURNING id, first_seen_generation",
    )
    .bind(library.id)
    .bind(&edition.rel_path)
    .bind(edition.format.as_str())
    .bind(edition.size)
    .bind(edition.modified)
    .bind(generation)
    .bind(generation)
    .bind(READ_VERSION)
    .bind(&read.error)
    .bind(read.drm)
    .bind(work)
    .bind(&read.title)
    .bind(&read.language)
    .bind(&read.isbn)
    .bind(&read.publisher)
    .bind(&read.published)
    .bind(&read.description)
    .bind(serde_json::to_string(&read.subjects)?)
    .bind(read.direction.map(Direction::as_str))
    .bind(read.age_rating)
    .bind(
        read.pages
            .as_ref()
            .map(|p| i64::try_from(p.len()).unwrap_or(i64::MAX)),
    )
    .bind(&read.cover)
    .bind(read.audio.as_ref().map(audio::Listening::duration))
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM book_credits WHERE edition_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let mut positions: HashMap<Role, i64> = HashMap::new();
    for (role, name) in &read.credits {
        let key = fold(name);
        if key.is_empty() {
            continue;
        }
        let person: i64 = sqlx::query_scalar(
            "INSERT INTO book_people (key, name) VALUES (?, ?)
             ON CONFLICT (key) DO UPDATE SET name = book_people.name RETURNING id",
        )
        .bind(&key)
        .bind(name)
        .fetch_one(&mut *tx)
        .await?;
        let position = positions.entry(*role).or_default();
        sqlx::query(
            "INSERT OR IGNORE INTO book_credits (edition_id, person_id, role, position)
             VALUES (?, ?, ?, ?)",
        )
        .bind(id)
        .bind(person)
        .bind(role.as_str())
        .bind(*position)
        .execute(&mut *tx)
        .await?;
        *position += 1;
    }
    save_parts(tx, id, read).await?;
    Ok(first_seen)
}

/// Saves an edition's comic pages and book chapters in place of those it had.
async fn save_parts(tx: &mut SqliteConnection, id: i64, read: &Read) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM book_pages WHERE edition_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    for (number, page) in read.pages.iter().flatten().enumerate() {
        sqlx::query(
            "INSERT INTO book_pages (edition_id, number, name, kind, double, chapter, width, height)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(i64::try_from(number)?)
        .bind(&page.name)
        .bind(&page.kind)
        .bind(page.double)
        .bind(&page.chapter)
        .bind(page.width)
        .bind(page.height)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("DELETE FROM book_chapters WHERE edition_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    for (number, chapter) in read.chapters.iter().flatten().enumerate() {
        sqlx::query(
            "INSERT INTO book_chapters (edition_id, number, title, parts, words, images)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(i64::try_from(number)?)
        .bind(&chapter.title)
        .bind(serde_json::to_string(&chapter.parts)?)
        .bind(i64::try_from(chapter.words)?)
        .bind(i64::try_from(chapter.images)?)
        .execute(&mut *tx)
        .await?;
    }
    save_listening(tx, id, read.audio.as_ref()).await
}

/// Saves an audiobook's parts and chapters in place of those it had.
async fn save_listening(
    tx: &mut SqliteConnection,
    id: i64,
    listening: Option<&audio::Listening>,
) -> anyhow::Result<()> {
    // Its chapters go with its parts.
    sqlx::query("DELETE FROM book_audio_parts WHERE edition_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let Some(listening) = listening else {
        return Ok(());
    };
    for (number, part) in listening.parts.iter().enumerate() {
        sqlx::query(
            "INSERT INTO book_audio_parts (edition_id, number, name, size, duration_seconds, codec)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(i64::try_from(number)?)
        .bind(&part.name)
        .bind(part.size)
        .bind(part.duration)
        .bind(&part.codec)
        .execute(&mut *tx)
        .await?;
    }
    for (number, chapter) in listening.chapters.iter().enumerate() {
        sqlx::query(
            "INSERT INTO book_audio_chapters (edition_id, number, title, part, start_seconds,
                 duration_seconds)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(i64::try_from(number)?)
        .bind(&chapter.title)
        .bind(i64::try_from(chapter.part)?)
        .bind(chapter.start)
        .bind(chapter.duration)
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

/// The work an edition holds, made or found by its key; returns its id. A work keeps the title
/// it was first given, and the series any of its editions names, as an edition named only by
/// its path (a PDF) knows less than one with metadata (its EPUB). An audiobook names no series
/// (see `named_from_path`), so never changes a work's. One no edition names may be worked out
/// ([`crate::books::series`]); an edition that names one takes its place.
async fn save_work(
    tx: &mut SqliteConnection,
    library: &Library,
    edition: &Found,
    read: &Read,
) -> anyhow::Result<i64> {
    let series = match read.series.as_deref().filter(|s| !fold(s).is_empty()) {
        Some(name) => Some(
            sqlx::query_scalar::<_, i64>(
                "INSERT INTO book_series (key, name) VALUES (?, ?)
                 ON CONFLICT (key) DO UPDATE SET name = book_series.name RETURNING id",
            )
            .bind(fold(name))
            .bind(name)
            .fetch_one(&mut *tx)
            .await?,
        ),
        None => None,
    };
    let author = read
        .credits
        .iter()
        .find(|(role, _)| *role == Role::Author)
        .map(|(_, name)| fold(name))
        .filter(|a| !a.is_empty());
    let title = fold(&read.title);
    let key = match (&read.series, &read.number, &author) {
        (Some(series), Some(number), _) if library.kind == LibraryKind::Comics => {
            format!("series:{}\u{1f}{}", fold(series), number.text)
        }
        (_, _, Some(author)) if library.kind != LibraryKind::Comics && !title.is_empty() => {
            format!("name:{author}\u{1f}{title}")
        }
        _ => format!("file:{}:{}", library.id, edition.rel_path),
    };
    keep_chapters_work(tx, library, edition, &key).await?;
    let id = sqlx::query_scalar(
        "INSERT INTO book_works (key, title, series_id, series_number, series_order)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT (key) DO UPDATE SET
             series_id = coalesce(excluded.series_id, book_works.series_id),
             series_number = iif(excluded.series_id IS NULL, book_works.series_number,
                 excluded.series_number),
             series_order = iif(excluded.series_id IS NULL, book_works.series_order,
                 excluded.series_order),
             series_from = iif(excluded.series_id IS NULL, book_works.series_from, NULL)
         RETURNING id",
    )
    .bind(&key)
    .bind(&read.title)
    .bind(series)
    .bind(series.and(read.number.as_ref()).map(|n| n.text.clone()))
    .bind(series.and(read.number.as_ref()).map(|n| n.value))
    .fetch_one(&mut *tx)
    .await?;
    Ok(id)
}

/// A chapter read before chapters were told from volumes shares its work's key with the volume
/// of the same number. When the work holds nothing but this file, it becomes the chapter's, so
/// what was read of it stays with it.
async fn keep_chapters_work(
    tx: &mut SqliteConnection,
    library: &Library,
    edition: &Found,
    key: &str,
) -> anyhow::Result<()> {
    let Some((series, number)) = key
        .split_once("\u{1f}c")
        .filter(|_| library.kind == LibraryKind::Comics)
    else {
        return Ok(());
    };
    sqlx::query(
        "UPDATE book_works SET key = ?1
         WHERE key = ?2 AND NOT EXISTS (SELECT 1 FROM book_works o WHERE o.key = ?1)
           AND EXISTS (SELECT 1 FROM book_editions e WHERE e.work_id = book_works.id
               AND e.library_id = ?3 AND e.rel_path = ?4)
           AND (SELECT count(*) FROM book_editions e WHERE e.work_id = book_works.id) = 1",
    )
    .bind(key)
    .bind(format!("{series}\u{1f}{number}"))
    .bind(library.id)
    .bind(&edition.rel_path)
    .execute(tx)
    .await?;
    Ok(())
}
