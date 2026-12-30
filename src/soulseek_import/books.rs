//! Bringing a finished Soulseek download of an ebook or audiobook home, as a torrent's is
//! ([`crate::transfer`]'s books): into `Author/Title/` in the wanted book's library, the
//! best-ranked format it holds (an ebook's one file named for the book, an audiobook's every file
//! by its own name). Every file is copied under its hidden part name first and checked against
//! the wanted book by what it says; only then is anything put in place. One that doesn't fit is
//! held for an admin, its part files removed and slskd's folder left as it is.

use super::*;
use crate::deluge::TorrentFile;
use crate::transfer::{Halted, WantedBook};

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

/// Brings download `id` for wanted book `book` home (unchecked when `anyway`) and records how it
/// went.
pub(super) async fn import(
    pool: &SqlitePool,
    downloads: &Path,
    id: i64,
    row: &Row,
    (book, anyway): (i64, bool),
) -> anyhow::Result<()> {
    let Some(wanted) = transfer::wanted_book(pool, book).await? else {
        let gone = Stop::Fail("it isn't for a wanted book any more".into());
        return transfer::finish(pool, id, row.attempts, Err(gone)).await;
    };
    let plan = match plan(pool, downloads, (book, id), row, &wanted).await? {
        Ok(plan) => plan,
        Err(stop) => return transfer::finish(pool, id, row.attempts, Err(stop)).await,
    };
    if let Some(waiting) = transfer::waiting_for(&plan.root) {
        return transfer::finish(pool, id, row.attempts, Err(waiting)).await;
    }
    let claimed = sqlx::query(
        "UPDATE downloads SET state = 'transferring', message = 'copying from slskd''s folder',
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
    match copy_checked(pool, id, &plan, check).await {
        Ok(()) => {
            let note = if anyway {
                "in the library, unchecked as an admin said"
            } else {
                "in the library"
            };
            let done = Ok((plan.dir.clone(), note.to_owned()));
            transfer::finish(pool, id, row.attempts, done).await?;
            sweep(pool, downloads, Some(id)).await
        }
        Err(Halted::Held(why)) => {
            transfer::clean_up(pool, id).await;
            transfer::hold(pool, id, &why).await
        }
        Err(Halted::Stop(stop)) => {
            if matches!(stop, Stop::Fail(_)) {
                transfer::clean_up(pool, id).await;
            }
            transfer::finish(pool, id, row.attempts, Err(stop)).await
        }
    }
}

/// Where download `id` for wanted book `book` goes and which of its files are brought: of the first format in the
/// kind's ranking it holds, as [`transfer::pick`] chooses.
async fn plan(
    pool: &SqlitePool,
    downloads: &Path,
    (book, id): (i64, i64),
    row: &Row,
    wanted: &WantedBook,
) -> anyhow::Result<Result<Plan, Stop>> {
    let (root, dir, title) = match transfer::book_destination(wanted) {
        Ok(found) => found,
        Err(stop) => return Ok(Err(stop)),
    };
    let ranking = crate::book_release::formats_taken(pool, book, id, &wanted.kind).await?;
    let stored: Stored = serde_json::from_str(&row.soulseek)?;
    let (downloads, kind) = (downloads.to_path_buf(), wanted.kind.clone());
    Ok(transfer::blocking(move || {
        let files = planning::own_files(&downloads, id, &stored, |_, name| !name.starts_with('.'))?;
        let listed: Vec<TorrentFile> = files
            .iter()
            .map(|f| TorrentFile {
                path: match f.folder.as_str() {
                    "" => f.name.clone(),
                    folder => format!("{folder}/{}", f.name),
                },
                size: i64::try_from(f.size).unwrap_or_default(),
            })
            .collect();
        let picked = match transfer::pick(&listed, &ranking, &kind, &title) {
            Ok(picked) => picked,
            Err(stop) => return Ok(Err(stop)),
        };
        let files = picked
            .into_iter()
            .map(|(file, name)| {
                let at = listed.iter().position(|l| l.path == file.path).unwrap_or(0);
                Planned {
                    remote: files[at].remote.clone(),
                    size: files[at].size,
                    folder: String::new(),
                    name,
                }
            })
            .collect();
        Ok(Ok(Plan { root, dir, files }))
    })
    .await
    .unwrap_or_else(Err))
}

/// Copies every file of the plan under its part name, checks the copies against `check` when
/// given, and only then puts them in place, each recorded as placed at once.
async fn copy_checked(
    pool: &SqlitePool,
    id: i64,
    plan: &Plan,
    check: Option<&WantedBook>,
) -> Result<(), Halted> {
    let (staged, placed) = stage_all(pool, id, plan).await?;
    if let Some(wanted) = check {
        let checked: Vec<(PathBuf, String)> = staged
            .iter()
            .map(|(p, _, n)| (p.clone(), n.clone()))
            .collect();
        if !checked.is_empty()
            && let Some(why) = transfer::misfit(wanted, &checked).await
        {
            return Err(Halted::Held(why));
        }
    }
    place_staged(pool, id, staged, placed).await?;
    Ok(())
}

/// A file copied under its part name: the part file, where it goes, and its name there.
pub(super) type Staged = (PathBuf, PathBuf, String);

/// Copies every file of the plan under its part name, leaving out those this download has
/// placed already; returns them with what it has placed.
pub(super) async fn stage_all(
    pool: &SqlitePool,
    id: i64,
    plan: &Plan,
) -> Result<(Vec<Staged>, Vec<String>), Stop> {
    transfer::mounted(&plan.root).await?;
    let db = |err: sqlx::Error| Stop::Retry(format!("the database: {err}"));
    let placed: String = sqlx::query_scalar("SELECT placed FROM downloads WHERE id = ?")
        .bind(id)
        .fetch_one(pool)
        .await
        .map_err(db)?;
    let placed: Vec<String> = serde_json::from_str(&placed).unwrap_or_default();
    transfer::make_dirs(pool, id, &plan.root, &plan.dir).await?;
    let mut staged: Vec<Staged> = Vec::new();
    for file in &plan.files {
        let target = plan.dir.join(&file.name);
        let partial = transfer::partial_path(&plan.dir, &file.name, id)?;
        transfer::record_partial(pool, id, &partial).await?;
        let mine = placed.contains(&target.to_string_lossy().into_owned());
        let (source, size) = (PathBuf::from(&file.remote), file.size);
        let (to, at) = (partial.clone(), target.clone());
        let copy = transfer::blocking(move || stage_one(&source, &to, &at, size, mine));
        let copied = crate::library::health::unless_down(&plan.root, copy)
            .await
            .map_err(|_| match crate::library::health::down_at(&plan.root) {
                Some(down) => Stop::Wait(transfer::waiting(&down)),
                None => Stop::Retry("the library stopped responding".into()),
            })??;
        if copied {
            staged.push((partial, target, file.name.clone()));
        }
    }
    Ok((staged, placed))
}

/// Puts each staged file in place, recording it as placed at once.
pub(super) async fn place_staged(
    pool: &SqlitePool,
    id: i64,
    staged: Vec<Staged>,
    mut placed: Vec<String>,
) -> Result<(), Stop> {
    let db = |err: sqlx::Error| Stop::Retry(format!("the database: {err}"));
    for (partial, target, _) in staged {
        let at = target.clone();
        transfer::blocking(move || transfer::place(&partial, &at)).await?;
        placed.push(target.to_string_lossy().into_owned());
        sqlx::query("UPDATE downloads SET placed = ? WHERE id = ?")
            .bind(serde_json::to_string(&placed).unwrap_or_default())
            .bind(id)
            .execute(pool)
            .await
            .map_err(db)?;
        // And which file it is, so "Wrong book" moves it only while it's still that file.
        transfer::record_placed(pool, id, &target).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
