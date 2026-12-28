//! Bringing a finished Soulseek download of comic volumes home, as a torrent's is
//! ([`crate::transfer`]'s comics): each file that is a wanted volume no comics library has, in
//! the best-ranked format the download holds it in, goes into `Series/Volume NN.ext` in the
//! wanted series' library. Each volume is copied under its hidden part name and checked on its
//! own, by its ComicInfo or else by its name and the peer's folders, before it's put in place:
//! the volumes that fit come home, and when one doesn't, the download is held for an admin with
//! why, and slskd's folder for it is left until the admin chooses.

use super::books::{Staged, place_staged, stage_all};
use super::*;
use crate::book_release::Wanted;
use crate::deluge::TorrentFile;

/// The wanted comic series download `id` is for, and whether an admin said to bring it home
/// unchecked; None when it isn't for a comic.
pub(super) async fn for_comic(pool: &SqlitePool, id: i64) -> sqlx::Result<Option<(i64, bool)>> {
    let row: Option<(Option<i64>, bool)> =
        sqlx::query_as("SELECT wanted_comic_id, import_anyway FROM downloads WHERE id = ?")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    Ok(row.and_then(|(comic, anyway)| comic.map(|comic| (comic, anyway))))
}

/// One volume planned: its name in the library, its number, and where it was on the peer's
/// machine, which its check reads the series from when the file says nothing.
struct Checked {
    name: String,
    number: f64,
    rel: String,
}

/// Brings download `id` for wanted comic series `comic` home (unchecked when `anyway`) and
/// records how it went.
pub(super) async fn import(
    pool: &SqlitePool,
    downloads: &Path,
    id: i64,
    row: &Row,
    (comic, anyway): (i64, bool),
) -> anyhow::Result<()> {
    let Some(wanted) = transfer::wanted_comic(pool, comic).await? else {
        let gone = Stop::Fail("it isn't for a wanted comic any more".into());
        return transfer::finish(pool, id, row.attempts, Err(gone)).await;
    };
    let (plan, checked) = match plan(pool, downloads, id, row, &wanted).await? {
        Ok(planned) => planned,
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
    let check = (!anyway).then_some(&wanted.wanted);
    match copy_checked(pool, id, &plan, &checked, check).await {
        Ok(misfits) if misfits.is_empty() => {
            let note = if anyway {
                "in the library, unchecked as an admin said"
            } else {
                "in the library"
            };
            let done = Ok((plan.dir.clone(), note.to_owned()));
            transfer::finish(pool, id, row.attempts, done).await?;
            sweep(pool, downloads, Some(id)).await
        }
        Ok(misfits) => {
            transfer::clean_up(pool, id).await;
            transfer::hold(pool, id, &misfits.join("; ")).await
        }
        Err(stop) => {
            if matches!(stop, Stop::Fail(_)) {
                transfer::clean_up(pool, id).await;
            }
            transfer::finish(pool, id, row.attempts, Err(stop)).await
        }
    }
}

/// Copies every volume of the plan under its part name, checks each against `check` when
/// given, and puts in place those that fit; returns why each one that didn't, didn't.
async fn copy_checked(
    pool: &SqlitePool,
    id: i64,
    plan: &Plan,
    checked: &[Checked],
    check: Option<&Wanted>,
) -> Result<Vec<String>, Stop> {
    let (staged, placed) = stage_all(pool, id, plan).await?;
    let Some(wanted) = check else {
        place_staged(pool, id, staged, placed).await?;
        return Ok(Vec::new());
    };
    transfer::say(
        pool,
        id,
        "checking each volume is the right one by what it says",
    )
    .await?;
    let mut misfits = Vec::new();
    let mut fitting: Vec<Staged> = Vec::with_capacity(staged.len());
    for (partial, target, name) in staged {
        let Some(volume) = checked.iter().find(|c| c.name == name) else {
            continue;
        };
        let why = transfer::comic_misfit(wanted, volume.number, &partial, &name, &volume.rel).await;
        match why {
            None => fitting.push((partial, target, name)),
            Some(why) => {
                let _ = tokio::fs::remove_file(&partial).await;
                misfits.push(format!("{name}: {why}"));
            }
        }
    }
    place_staged(pool, id, fitting, placed).await?;
    Ok(misfits)
}

/// Where the download goes and which of its files are brought, each as the volume it is, as
/// [`transfer::comic_volumes`] chooses from the files in slskd's folder for it.
async fn plan(
    pool: &SqlitePool,
    downloads: &Path,
    id: i64,
    row: &Row,
    wanted: &transfer::WantedComic,
) -> anyhow::Result<Result<(Plan, Vec<Checked>), Stop>> {
    let (root, dir) = match transfer::comic_destination(wanted) {
        Ok(found) => found,
        Err(stop) => return Ok(Err(stop)),
    };
    let ranking = crate::book_release::rules(pool).await?.comics;
    let decided = transfer::decided_volumes(pool, id).await?;
    let stored: Stored = serde_json::from_str(&row.soulseek)?;
    let coloured = transfer::decided_coloured(pool, id).await?;
    let wanted = wanted.wanted.of_release(coloured).into_owned();
    let downloads = downloads.to_path_buf();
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
        let volumes = match transfer::comic_volumes(&listed, &ranking, &wanted, &decided) {
            Ok(volumes) => volumes,
            Err(stop) => return Ok(Err(stop)),
        };
        // The peer's folder, with "/" between its parts, as the library reads names.
        let peer = crate::soulseek::parts(&stored.folder).join("/");
        let mut checked = Vec::with_capacity(volumes.len());
        let mut planned = Vec::with_capacity(volumes.len());
        for volume in volumes {
            let at = listed
                .iter()
                .position(|l| l.path == volume.file.path)
                .unwrap_or(0);
            checked.push(Checked {
                name: volume.name.clone(),
                number: volume.number,
                rel: format!("{peer}/{}", volume.file.path),
            });
            planned.push(Planned {
                remote: files[at].remote.clone(),
                size: files[at].size,
                folder: String::new(),
                name: volume.name,
            });
        }
        let plan = Plan {
            root,
            dir,
            files: planned,
        };
        Ok(Ok((plan, checked)))
    })
    .await
    .unwrap_or_else(Err))
}

#[cfg(test)]
mod tests;
