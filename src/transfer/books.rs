//! Bringing a downloaded ebook or audiobook home: into `Author/Title/` in the wanted book's
//! library, each file under its hidden part name first. Before anything is put in place the
//! copies are checked against the wanted book ([`fits`]); one that doesn't fit, or says nothing
//! about itself, is held: its part files go, it stays on the download server, and it waits for
//! an admin's "Import anyway" or "Wrong book". Only the best-ranked format the release has is
//! fetched (an ebook is one file of it), and MOBI and AZW3 never are.

use super::*;

mod fits;

pub(crate) use fits::misfit;

/// The wanted book a download is for, with where it goes.
#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct WantedBook {
    pub(crate) kind: String,
    pub(crate) title: String,
    pub(crate) author: String,
    pub(crate) language: Option<String>,
    /// Its ISBN-13s: the one asked for and its Open Library work's.
    #[sqlx(skip)]
    pub(crate) isbns: Vec<String>,
    /// The path of the library it goes in; None when it has none of its kind.
    pub(crate) library: Option<String>,
}

/// Why a copy came to a halt: a transfer's own reasons, or held for an admin.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Halted {
    Stop(Stop),
    Held(String),
}

impl From<Stop> for Halted {
    fn from(stop: Stop) -> Self {
        Halted::Stop(stop)
    }
}

/// The wanted book `id`, if there is one.
pub(crate) async fn wanted_book(pool: &SqlitePool, id: i64) -> anyhow::Result<Option<WantedBook>> {
    let book: Option<WantedBook> = sqlx::query_as(
        "SELECT w.kind, w.title, w.author, w.language, l.path AS library
         FROM wanted_books w
         LEFT JOIN libraries l ON l.id = w.library_id
             AND l.kind = CASE w.kind WHEN 'book' THEN 'books' ELSE 'audiobooks' END
         WHERE w.id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let Some(mut book) = book else {
        return Ok(None);
    };
    book.isbns = sqlx::query_scalar(
        "SELECT isbn FROM wanted_books WHERE id = ?1 AND isbn IS NOT NULL
         UNION SELECT isbn FROM wanted_book_isbns WHERE wanted_book_id = ?1",
    )
    .bind(id)
    .fetch_all(pool)
    .await?;
    Ok(Some(book))
}

/// The wanted book download `id` is for, and whether an admin said to bring it home unchecked;
/// None when it isn't for a book.
pub(super) async fn for_book(pool: &SqlitePool, id: i64) -> sqlx::Result<Option<(i64, bool)>> {
    let row: Option<(Option<i64>, bool)> =
        sqlx::query_as("SELECT wanted_book_id, import_anyway FROM downloads WHERE id = ?")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    Ok(row.and_then(|(book, anyway)| book.map(|book| (book, anyway))))
}

/// Brings a finished download for wanted book `book` home (unchecked when `anyway`), and
/// records how it went.
pub(super) async fn transfer(
    pool: &SqlitePool,
    seedbox: &Seedbox,
    id: i64,
    row: &Row,
    (book, anyway): (i64, bool),
) -> anyhow::Result<()> {
    let Some(wanted) = wanted_book(pool, book).await? else {
        let gone = Stop::Fail("it isn't for a wanted book any more".into());
        return finish(pool, id, row.attempts, Err(gone)).await;
    };
    let plan = match plan(pool, seedbox, row, &wanted, (book, id)).await? {
        Ok(plan) => plan,
        Err(stop) => return finish(pool, id, row.attempts, Err(stop)).await,
    };
    if let Some(waiting) = waiting_for(&plan.root) {
        return finish(pool, id, row.attempts, Err(waiting)).await;
    }
    let claimed = sqlx::query(
        "UPDATE downloads SET state = 'transferring', message = 'connecting to the download server',
             updated_at = ?
         WHERE id = ? AND state = 'completed' AND held IS NULL",
    )
    .bind(unix_now())
    .bind(id)
    .execute(pool)
    .await?
    .rows_affected();
    if claimed == 0 {
        return Ok(());
    }
    let check = (!anyway).then_some(&wanted);
    match copy_checked(pool, seedbox, id, &plan, check).await {
        Ok(()) => {
            let note = if anyway {
                "in the library, unchecked as an admin said"
            } else {
                "in the library"
            };
            finish(pool, id, row.attempts, Ok((plan.dir.clone(), note.into()))).await
        }
        Err(Halted::Held(why)) => {
            clean_up(pool, id).await;
            hold(pool, id, &why).await
        }
        Err(Halted::Stop(stop)) => {
            if matches!(stop, Stop::Fail(_)) {
                clean_up(pool, id).await;
            }
            finish(pool, id, row.attempts, Err(stop)).await
        }
    }
}

/// Holds download `id` for an admin: nothing of it is in the library, and it's not tried again
/// until an admin chooses.
pub(crate) async fn hold(pool: &SqlitePool, id: i64, why: &str) -> anyhow::Result<()> {
    let why: String = why.chars().take(500).collect();
    let book: bool = sqlx::query_scalar(
        "SELECT wanted_book_id IS NOT NULL OR wanted_comic_id IS NOT NULL FROM downloads
         WHERE id = ?",
    )
    .bind(id)
    .fetch_one(pool)
    .await?;
    sqlx::query(
        "UPDATE downloads SET state = 'completed', held = ?, next_attempt_at = NULL,
             message = ?, updated_at = ?
         WHERE id = ?",
    )
    .bind(&why)
    .bind(format!(
        "held for an admin: {why}; choose Import anyway or {}",
        if book { "Wrong book" } else { "Block it" }
    ))
    .bind(unix_now())
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Copies every file of the plan under its part name, checks the copies against `check` when
/// given, and only then puts them in place.
async fn copy_checked(
    pool: &SqlitePool,
    seedbox: &Seedbox,
    id: i64,
    plan: &Plan,
    check: Option<&WantedBook>,
) -> Result<(), Halted> {
    mounted(&plan.root).await?;
    let connection = seedbox
        .connect()
        .await
        .map_err(|err| Stop::Retry(err.to_string()))?;
    make_dirs(pool, id, &plan.root, &plan.dir).await?;
    let db = |err: sqlx::Error| Stop::Retry(format!("the database: {err}"));
    let placed: String = sqlx::query_scalar("SELECT placed FROM downloads WHERE id = ?")
        .bind(id)
        .fetch_one(pool)
        .await
        .map_err(db)?;
    let placed: Vec<String> = serde_json::from_str(&placed).unwrap_or_default();
    let mut tracker = Tracker::new(pool, id, &plan.files);
    let copied = tracker.progress();
    let staged = tokio::select! {
        staged = copy_files(pool, &connection, plan, id, &placed, &mut tracker) => staged?,
        stop = watch(&copied, &plan.root, STALLED_AFTER, WATCH_EVERY) => return Err(stop.into()),
    };
    if let Some(wanted) = check {
        say(
            pool,
            id,
            "checking it's the right book by what its files say",
        )
        .await?;
        let files: Vec<(PathBuf, String)> = staged
            .iter()
            .map(|s| {
                let path = s.partial.clone().unwrap_or_else(|| s.target.clone());
                (path, s.name.clone())
            })
            .collect();
        if let Some(why) = fits::misfit(wanted, &files).await {
            return Err(Halted::Held(why));
        }
    }
    place_all(pool, id, staged, placed).await?;
    Ok(())
}

/// Where a wanted book goes: its library, `Author/Title/` in it, and the title as a file name.
pub(crate) fn destination(wanted: &WantedBook) -> Result<(PathBuf, PathBuf, String), Stop> {
    let Some(library) = wanted.library.as_deref() else {
        return Err(Stop::Fail(format!(
            "the wanted {} has no {} library to go in",
            wanted.kind,
            if wanted.kind == "book" {
                "books"
            } else {
                "audiobooks"
            }
        )));
    };
    let (author, title) = (
        folder_name(&wanted.author, None),
        folder_name(&wanted.title, None),
    );
    if author.is_empty() || title.is_empty() {
        return Err(Stop::Fail(
            "its author or title makes no folder name".into(),
        ));
    }
    let root = PathBuf::from(library);
    let dir = root.join(&author).join(&title);
    Ok((root, dir, title))
}

/// Where download `id` for wanted book `book` goes and what of it is fetched: the best-ranked
/// format the release has, one file of it for an ebook, every file of it for an audiobook.
async fn plan(
    pool: &SqlitePool,
    seedbox: &Seedbox,
    row: &Row,
    wanted: &WantedBook,
    (book, id): (i64, i64),
) -> anyhow::Result<Result<Plan, Stop>> {
    let (root, dir, title) = match destination(wanted) {
        Ok(found) => found,
        Err(stop) => return Ok(Err(stop)),
    };
    let (Some(save_path), Some(files)) = (row.save_path.as_deref(), row.files.as_deref()) else {
        return Ok(Err(Stop::Fail(
            "Deluge didn't say where its files are".into(),
        )));
    };
    let Some(remote_dir) = seedbox.sftp_path(save_path) else {
        return Ok(Err(Stop::Fail(format!(
            "Deluge keeps it in {save_path}, outside the folder MELETE_SEEDBOX_PATHS maps"
        ))));
    };
    let files: Vec<TorrentFile> = serde_json::from_str(files)?;
    let ranking = crate::book_release::formats_taken(pool, book, id, &wanted.kind).await?;
    Ok(
        pick(&files, &ranking, &wanted.kind, &title).map(|picked| Plan {
            root,
            dir,
            files: picked
                .into_iter()
                .map(|(file, name)| Planned {
                    remote: match remote_dir.as_str() {
                        "/" => format!("/{}", file.path),
                        dir => format!("{dir}/{}", file.path),
                    },
                    size: u64::try_from(file.size).unwrap_or_default(),
                    folder: String::new(),
                    name,
                })
                .collect(),
        }),
    )
}

/// Refuses a list naming a file outside the torrent's folder.
pub(crate) fn odd_paths(files: &[TorrentFile]) -> Result<(), Stop> {
    for file in files {
        let parts: Vec<&str> = file.path.split('/').collect();
        if crate::deluge::streaming::reserved(&file.path) {
            return Err(Stop::Fail("this folder is reserved for streaming".into()));
        }
        if file.path.starts_with('/')
            || parts
                .iter()
                .any(|p| p.is_empty() || *p == "." || *p == "..")
        {
            return Err(Stop::Fail(format!(
                "Deluge lists a file with an odd path: {:?}",
                file.path
            )));
        }
    }
    Ok(())
}

/// The files fetched, with their names in the library: of the first format in `ranking` the
/// release has, an ebook's one file (named for the book) or an audiobook's every file (by its
/// own name). Paths that leave the torrent's folder are refused.
pub(crate) fn pick<'a>(
    files: &'a [TorrentFile],
    ranking: &[String],
    kind: &str,
    title: &str,
) -> Result<Vec<(&'a TorrentFile, String)>, Stop> {
    odd_paths(files)?;
    let name = |file: &TorrentFile| file.path.rsplit('/').next().unwrap_or_default().to_owned();
    for format in ranking {
        let extension = format.to_lowercase();
        let of: Vec<&TorrentFile> = files
            .iter()
            .filter(|f| has_extension(&f.path, &[extension.as_str()]))
            .collect();
        match (kind, of.len()) {
            (_, 0) => continue,
            ("book", 1) => return Ok(vec![(of[0], format!("{title}.{extension}"))]),
            ("book", n) => {
                return Err(Stop::Fail(format!(
                    "it holds {n} {format} files, so which is the book can't be told"
                )));
            }
            _ => {
                let picked: Vec<(&TorrentFile, String)> =
                    of.iter().map(|f| (*f, name(f))).collect();
                if let Some((_, twice)) = picked
                    .iter()
                    .enumerate()
                    .find(|(i, (_, n))| picked[..*i].iter().any(|(_, m)| m == n))
                {
                    return Err(Stop::Fail(format!(
                        "two of its files are named {}",
                        twice.1
                    )));
                }
                return Ok(picked);
            }
        }
    }
    Err(Stop::Fail(format!(
        "it holds no {} file in a format taken ({})",
        kind,
        ranking.join(", ")
    )))
}

#[cfg(test)]
mod tests;
