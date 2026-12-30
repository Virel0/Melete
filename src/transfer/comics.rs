//! Bringing a downloaded comic or manga home, one volume at a time: each file of the release
//! that is a wanted volume no comics library has, in the best-ranked format the release holds
//! it in, goes into `Series/Volume NN.ext` in the wanted series' library (the series' own folder
//! there when the library has some of it already). A file whose volume can't be told is left
//! out, as is an omnibus of several volumes. Each volume is copied under its hidden part name
//! and checked on its own ([`fits`]) before it's put in place: the volumes that fit come home,
//! and when one doesn't, the download is held for an admin with why, as a book's is.

use super::*;
use crate::book_release::{self, Wanted};
use crate::books::naming::{self, Number};

mod fits;

pub(crate) use fits::misfit;

/// The wanted comic series a download is for: what it wants, and where it goes.
pub(crate) struct WantedComic {
    pub(crate) wanted: Wanted,
    /// The path of its comics library; None when it has none.
    library: Option<String>,
    /// Its folder in that library, when the library has some of the series already.
    folder: Option<String>,
}

/// One volume of the release to bring home, or one chapter.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Volume<'a> {
    pub(crate) file: &'a TorrentFile,
    pub(crate) number: f64,
    /// Its name in the library: "Volume 03.cbz", "Chapter 012.cbz".
    pub(crate) name: String,
}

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

/// The wanted comic series `id`, with its library and its folder there.
pub(crate) async fn wanted_comic(
    pool: &SqlitePool,
    id: i64,
) -> anyhow::Result<Option<WantedComic>> {
    let Some(wanted) = book_release::wanted_comic(pool, id).await? else {
        return Ok(None);
    };
    let (library, folder): (Option<String>, Option<String>) = sqlx::query_as(
        "SELECT l.path,
             (SELECT e.rel_path FROM book_series s
              JOIN book_works k ON k.series_id = s.id
              JOIN book_editions e ON e.work_id = k.id AND e.missing_since IS NULL
                  AND e.library_id = l.id
              WHERE s.key = w.key ORDER BY k.chapter, e.id LIMIT 1)
         FROM wanted_comics w
         LEFT JOIN libraries l ON l.id = w.library_id AND l.kind = 'comics'
         WHERE w.id = ?",
    )
    .bind(id)
    .fetch_one(pool)
    .await?;
    // A volume's folder, when it isn't at the library's top.
    let folder = folder.and_then(|rel| {
        let parent = Path::new(&rel).parent()?.to_string_lossy().into_owned();
        (!parent.is_empty()).then_some(parent)
    });
    Ok(Some(WantedComic {
        wanted,
        library,
        folder,
    }))
}

/// Brings a finished download for wanted comic series `comic` home (unchecked when `anyway`),
/// and records how it went.
pub(super) async fn transfer(
    pool: &SqlitePool,
    seedbox: &Seedbox,
    id: i64,
    row: &Row,
    (comic, anyway): (i64, bool),
) -> anyhow::Result<()> {
    let Some(wanted) = wanted_comic(pool, comic).await? else {
        let gone = Stop::Fail("it isn't for a wanted comic any more".into());
        return finish(pool, id, row.attempts, Err(gone)).await;
    };
    let plan = match plan(pool, seedbox, id, row, &wanted).await? {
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
    let check = (!anyway).then_some(&wanted.wanted);
    match copy_checked(pool, seedbox, id, &plan, check).await {
        Ok(misfits) if misfits.is_empty() => {
            let note = if anyway {
                "in the library, unchecked as an admin said"
            } else {
                "in the library"
            };
            finish(pool, id, row.attempts, Ok((plan.dir.clone(), note.into()))).await
        }
        Ok(misfits) => {
            clean_up(pool, id).await;
            hold(pool, id, &misfits.join("; ")).await
        }
        Err(stop) => {
            if matches!(stop, Stop::Fail(_)) {
                clean_up(pool, id).await;
            }
            finish(pool, id, row.attempts, Err(stop)).await
        }
    }
}

/// Copies every volume of the plan under its part name, checks each against `check` when
/// given, and puts in place those that fit; returns why each one that didn't, didn't.
async fn copy_checked(
    pool: &SqlitePool,
    seedbox: &Seedbox,
    id: i64,
    plan: &Plan,
    check: Option<&Wanted>,
) -> Result<Vec<String>, Stop> {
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
        stop = watch(&copied, &plan.root, STALLED_AFTER, WATCH_EVERY) => return Err(stop),
    };
    let mut misfits = Vec::new();
    let mut fitting = Vec::with_capacity(staged.len());
    if check.is_some() {
        say(
            pool,
            id,
            "checking each volume is the right one by what it says",
        )
        .await?;
    }
    for staged in staged {
        let (Some(wanted), Some(partial)) = (check, staged.partial.as_deref()) else {
            fitting.push(staged);
            continue;
        };
        let planned = plan.files.iter().find(|f| f.name == staged.name);
        let rel = planned.map_or(staged.name.as_str(), |f| f.remote.as_str());
        let number = naming::comic(&staged.name, false)
            .number
            .map_or(0.0, |n| n.value);
        match fits::misfit(wanted, number, partial, &staged.name, rel).await {
            None => fitting.push(staged),
            Some(why) => {
                let _ = tokio::fs::remove_file(partial).await;
                misfits.push(format!("{}: {why}", staged.name));
            }
        }
    }
    place_all(pool, id, fitting, placed).await?;
    Ok(misfits)
}

/// Where the download goes and which of its files are fetched, each as the volume it is.
async fn plan(
    pool: &SqlitePool,
    seedbox: &Seedbox,
    id: i64,
    row: &Row,
    comic: &WantedComic,
) -> anyhow::Result<Result<Plan, Stop>> {
    let (root, dir) = match destination(comic) {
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
    let decided = decided_volumes(pool, id).await?;
    let wanted = comic.wanted.of_release(decided_coloured(pool, id).await?);
    let rules = book_release::rules(pool).await?;
    Ok(
        volumes(&files, &rules.comics, &wanted, &decided).map(|volumes| Plan {
            root,
            dir,
            files: volumes
                .into_iter()
                .map(|volume| Planned {
                    remote: match remote_dir.as_str() {
                        "/" => format!("/{}", volume.file.path),
                        dir => format!("{dir}/{}", volume.file.path),
                    },
                    size: u64::try_from(volume.file.size).unwrap_or_default(),
                    folder: String::new(),
                    name: volume.name,
                })
                .collect(),
        }),
    )
}

/// Where a wanted comic's volumes go: its library, and its series' folder there (the one the
/// library has, else one named for the series).
pub(crate) fn destination(comic: &WantedComic) -> Result<(PathBuf, PathBuf), Stop> {
    let Some(library) = comic.library.as_deref() else {
        return Err(Stop::Fail(
            "the wanted comic has no comics library to go in".into(),
        ));
    };
    let folder = match &comic.folder {
        Some(folder) => folder.clone(),
        None => folder_name(&comic.wanted.title, None),
    };
    if folder.is_empty() {
        return Err(Stop::Fail("its series makes no folder name".into()));
    }
    let root = PathBuf::from(library);
    let dir = root.join(&folder);
    Ok((root, dir))
}

/// The volumes download `id`'s name said, as the search decided.
pub(crate) async fn decided_volumes(pool: &SqlitePool, id: i64) -> anyhow::Result<Vec<String>> {
    let decision: String = sqlx::query_scalar("SELECT decision FROM downloads WHERE id = ?")
        .bind(id)
        .fetch_one(pool)
        .await?;
    let decision: serde_json::Value = serde_json::from_str(&decision).unwrap_or_default();
    Ok(decision["volumes"]
        .as_array()
        .map(|v| {
            v.iter()
                .filter_map(|n| n.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default())
}

/// Whether download `id`'s name said it's coloured, as the search decided.
pub(crate) async fn decided_coloured(pool: &SqlitePool, id: i64) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT coalesce(json_extract(decision, '$.coloured'), 0) = 1 FROM downloads WHERE id = ?",
    )
    .bind(id)
    .fetch_one(pool)
    .await
}

/// A volume's number as a file name gives it: two digits for a whole one ("03"), else as it
/// is ("10.5").
pub(crate) fn volume_label(number: f64) -> String {
    if number.fract() == 0.0 {
        format!("{:02}", number as i64)
    } else {
        number.to_string()
    }
}

/// A chapter's number in its file's name: "012", "012.5".
pub(crate) fn chapter_label(number: f64) -> String {
    let part = number.to_string();
    match part.split_once('.') {
        Some((whole, part)) => format!("{whole:0>3}.{part}"),
        None => format!("{part:0>3}"),
    }
}

/// The one volume or chapter a file's name says it is, with whether it's a chapter, read as
/// release names are ("v03", "Vol. 3") or as the library reads names ("Series/Volume 03.cbz",
/// "Series 003", "Series c012"); None for an omnibus of several or a name that says none.
fn number_of(path: &str) -> Option<(f64, bool)> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let named = naming::comic(path, false);
    let said = named.number.map(|n| n.value);
    if named.chapter {
        return said.map(|n| (n, true));
    }
    match book_release::parse(name).volumes {
        Some((first, last)) if first.value == last.value => Some((first.value, false)),
        Some(_) => None,
        None => said.map(|n| (n, false)),
    }
}

/// The one volume or chapter ("c12") a release's name was decided to be, as [`number_of`].
fn decided_number(decided: &[String]) -> Option<(f64, bool)> {
    let [one] = decided else { return None };
    let chapter = one.strip_prefix('c');
    Number::parse(chapter.unwrap_or(one)).map(|n| (n.value, chapter.is_some()))
}

/// Whether a volume, or a chapter, is wanted and not here.
fn is_wanted(wanted: &Wanted, (number, chapter): (f64, bool)) -> bool {
    if chapter {
        return wanted.chapters.as_ref().is_some_and(|c| c.wants(number));
    }
    let at = Number {
        text: number.to_string(),
        value: number,
    };
    !book_release::wanted_volumes(wanted, &at, &at).is_empty()
}

/// The release's files that are wanted volumes (or chapters, when they're wanted), each in the best format of `ranking` the
/// release holds it in. A file whose volume can't be told is taken only when it's the release's
/// one comic file and its name said one volume (`decided`).
pub(crate) fn volumes<'a>(
    files: &'a [TorrentFile],
    ranking: &[String],
    wanted: &Wanted,
    decided: &[String],
) -> Result<Vec<Volume<'a>>, Stop> {
    books::odd_paths(files)?;
    let extensions: Vec<String> = ranking.iter().map(|f| f.to_lowercase()).collect();
    let comics: Vec<(&TorrentFile, usize)> = files
        .iter()
        .filter(|f| {
            !f.path
                .split('/')
                .any(|p| p.starts_with('.') || p.eq_ignore_ascii_case("__macosx"))
        })
        .filter_map(|f| {
            let rank = extensions
                .iter()
                .position(|e| has_extension(&f.path, &[e.as_str()]))?;
            Some((f, rank))
        })
        .collect();
    let mut best: Vec<((f64, bool), &TorrentFile, usize)> = Vec::new();
    for (file, rank) in &comics {
        let said = number_of(&file.path).or_else(|| {
            (comics.len() == 1)
                .then(|| decided_number(decided))
                .flatten()
        });
        let Some(number) = said else { continue };
        if !is_wanted(wanted, number) {
            continue;
        }
        match best.iter_mut().find(|(n, ..)| *n == number) {
            Some(found) if *rank < found.2 => *found = (number, file, *rank),
            Some(_) => {}
            None => best.push((number, file, *rank)),
        }
    }
    if best.is_empty() {
        return Err(Stop::Fail(format!(
            "it holds no wanted volume in a format taken ({})",
            ranking.join(", ")
        )));
    }
    best.sort_by(|((a, a_chapter), ..), ((b, b_chapter), ..)| {
        a_chapter.cmp(b_chapter).then_with(|| a.total_cmp(b))
    });
    Ok(best
        .into_iter()
        .map(|((number, chapter), file, rank)| Volume {
            file,
            number,
            name: match chapter {
                true => format!("Chapter {}.{}", chapter_label(number), extensions[rank]),
                // It lands beside the black and white one it's to replace.
                false if wanted.better.volumes.contains(&number) => format!(
                    "Volume {} (Coloured).{}",
                    volume_label(number),
                    extensions[rank]
                ),
                false => format!("Volume {}.{}", volume_label(number), extensions[rank]),
            },
        })
        .collect())
}

#[cfg(test)]
mod tests;
