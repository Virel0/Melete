//! Putting a file someone sent into a library: as `Author/Title/Title.epub` among books, or
//! `Series/Volume 03.cbz` among comics, the same names a download gets. It's copied beside its
//! place under a hidden name first, then put in place in one step that never replaces a file.

use serde::Deserialize;

use super::*;
use crate::access::Access;
use crate::books::naming::Number;
use crate::search_keys::fold;
use crate::transfer::{create_dirs, folder_name, move_without_replacing};

/// The longest title, name or series taken.
const LONGEST: usize = 200;

/// What a file is and where it goes, as whoever sent it says.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Details {
    /// A books or comics library they may see.
    pub library_id: i64,
    /// A book's title; for a comic, only used when it has no volume.
    pub title: Option<String>,
    /// Who wrote the book.
    pub author: Option<String>,
    /// The comic's series.
    pub series: Option<String>,
    /// Which volume of it.
    pub volume: Option<String>,
}

/// Where a file goes: its library's folder, the folder in it, and its name there.
struct Destination {
    root: PathBuf,
    dir: PathBuf,
    name: String,
}

/// Adds the file `id` of `user`'s to a library. Answers the library's id, which is asked to be
/// scanned: the book shows once it has been.
pub async fn add(
    pool: &SqlitePool,
    uploads: &Arc<Uploads>,
    folder: &Path,
    (user, access): (&User, &Access),
    (id, details): (&str, &Details),
) -> anyhow::Result<Result<i64, Refused>> {
    if !may_add(pool, user).await? {
        return Ok(Err(Refused::NotAllowed));
    }
    let Some(mut claim) = uploads.claim(folder, user.id, id) else {
        return Ok(Err(Refused::NotFound));
    };
    let to = match destination(pool, access, &claim.seen, details).await? {
        Ok(to) => to,
        Err(refused) => return Ok(Err(refused)),
    };
    if let Some(down) = crate::library::health::down_at(&to.root) {
        return Ok(Err(Refused::Conflict(format!(
            "{} ({})",
            down.saying(),
            down.why
        ))));
    }
    let (user, library) = (user.id, details.library_id);
    let had_files = crate::library::new_empty::had_anything(pool, library).await?;
    // Finished even if whoever asked goes away meanwhile.
    tokio::task::spawn_blocking(move || {
        put(&claim, &to, had_files)?;
        claim.added = true;
        let format = claim.seen.format;
        tracing::info!(user, library, format, "added a book file");
        crate::jobs::request_folder_scan(library, None);
        Ok(library)
    })
    .await
    .map_err(Into::into)
}

/// A text of the details, tidied; None when it's empty.
///
/// # Errors
///
/// What's wrong with it, by `what` it is.
fn text(given: Option<&String>, what: &str) -> Result<Option<String>, Refused> {
    let tidy = given.map_or_else(String::new, |t| {
        t.split_whitespace().collect::<Vec<_>>().join(" ")
    });
    if tidy.is_empty() {
        return Ok(None);
    }
    // Something must be left to name a folder and to find it by.
    if tidy.len() > LONGEST
        || tidy.chars().any(char::is_control)
        || folder_name(&tidy, None).is_empty()
        || fold(&tidy).is_empty()
    {
        return Err(Refused::Invalid(format!(
            "{what} is at most {LONGEST} characters, with a letter or digit"
        )));
    }
    Ok(Some(tidy))
}

/// Where the file goes by what's said of it, unless a library the user may see has it already.
async fn destination(
    pool: &SqlitePool,
    access: &Access,
    seen: &Seen,
    details: &Details,
) -> anyhow::Result<Result<Destination, Refused>> {
    let library: Option<(String, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT l.kind, l.path FROM libraries l WHERE l.id = ? AND {}",
        access.library_sql("l.id")
    )))
    .bind(details.library_id)
    .fetch_optional(pool)
    .await?;
    let (kind, root) = match library {
        Some((kind, root)) if kind == "books" || kind == "comics" => (kind, PathBuf::from(root)),
        _ => {
            return Ok(Err(Refused::Invalid(
                "library_id names no books or comics library".into(),
            )));
        }
    };
    let fits = seen.kind == "either" || (seen.kind == "comic") == (kind == "comics");
    if !fits {
        return Ok(Err(Refused::Invalid(format!(
            "a {} file doesn't go in a {kind} library",
            seen.format.to_uppercase()
        ))));
    }
    if kind == "books" {
        among_books(pool, access, seen, details, root).await
    } else {
        among_comics(pool, access, seen, details, root).await
    }
}

async fn among_books(
    pool: &SqlitePool,
    access: &Access,
    seen: &Seen,
    details: &Details,
    root: PathBuf,
) -> anyhow::Result<Result<Destination, Refused>> {
    let given = text(details.title.as_ref(), "title")
        .and_then(|title| Ok((title, text(details.author.as_ref(), "author")?)));
    let (title, author) = match given {
        Ok((Some(title), Some(author))) => (title, author),
        Ok(_) => {
            return Ok(Err(Refused::Invalid(
                "a book needs its title and its author".into(),
            )));
        }
        Err(refused) => return Ok(Err(refused)),
    };
    if crate::book_requests::work_in_library(pool, access, "book", &author, &title, &[]).await? {
        return Ok(Err(Refused::Conflict(
            "that book is in the library already".into(),
        )));
    }
    let named = folder_name(&title, None);
    Ok(Ok(Destination {
        dir: root.join(folder_name(&author, None)).join(&named),
        name: format!("{named}.{}", seen.format),
        root,
    }))
}

async fn among_comics(
    pool: &SqlitePool,
    access: &Access,
    seen: &Seen,
    details: &Details,
    root: PathBuf,
) -> anyhow::Result<Result<Destination, Refused>> {
    let given = text(details.series.as_ref(), "series")
        .and_then(|series| Ok((series, text(details.title.as_ref(), "title")?)));
    let (series, title) = match given {
        Ok((Some(series), title)) => (series, title),
        Ok(_) => return Ok(Err(Refused::Invalid("a comic needs its series".into()))),
        Err(refused) => return Ok(Err(refused)),
    };
    // A volume's number, and whether it's a chapter's instead ("c12").
    let volume = match details.volume.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(said) => {
            let chapter = said.strip_prefix(['c', 'C']);
            let Some(number) = Number::parse(chapter.unwrap_or(said)) else {
                let why = "volume is a number, or c and a number for a chapter";
                return Ok(Err(Refused::Invalid(why.into())));
            };
            Some((number, chapter.is_some()))
        }
    };
    let stem = match (&volume, &title) {
        (Some((n, true)), _) => format!("Chapter {}", crate::transfer::chapter_label(n.value)),
        (Some((n, false)), _) => format!("Volume {}", crate::transfer::volume_label(n.value)),
        (None, Some(title)) => folder_name(title, None),
        (None, None) => folder_name(&series, None),
    };
    if let Some((number, chapter)) = &volume {
        let (c, what) = if *chapter {
            ("c", "chapter")
        } else {
            ("", "volume")
        };
        let there: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT EXISTS (SELECT 1 FROM book_works w
                 JOIN book_editions e ON e.work_id = w.id AND e.missing_since IS NULL
                 JOIN libraries l ON l.id = e.library_id AND l.kind = 'comics'
                 WHERE w.key = ? AND {})",
            access.edition_sql("e")
        )))
        .bind(format!("series:{}\u{1f}{c}{}", fold(&series), number.text))
        .fetch_one(pool)
        .await?;
        if there {
            return Ok(Err(Refused::Conflict(format!(
                "that {what} is in the library already"
            ))));
        }
    }
    // The series' own folder there, when the library has some of it.
    let known: Option<String> = sqlx::query_scalar(
        "SELECT e.rel_path FROM book_series s
         JOIN book_works k ON k.series_id = s.id
         JOIN book_editions e ON e.work_id = k.id AND e.missing_since IS NULL
             AND e.library_id = ?
         WHERE s.key = ? AND instr(e.rel_path, '/') > 0 ORDER BY e.id LIMIT 1",
    )
    .bind(details.library_id)
    .bind(fold(&series))
    .fetch_optional(pool)
    .await?;
    let known = known.and_then(|rel| Some(Path::new(&rel).parent()?.to_path_buf()));
    Ok(Ok(Destination {
        dir: root.join(known.unwrap_or_else(|| folder_name(&series, None).into())),
        name: format!("{stem}.{}", seen.format),
        root,
    }))
}

/// Copies the file at `from` to its place, whole or not at all; the folders made for it go too
/// when it can't be.
fn put(claim: &Claim, to: &Destination, had_files: bool) -> Result<(), Refused> {
    // The regular check may not have seen a share go yet, and a file put in the folder under it
    // would make that look like the library. A library that never had files is left to it.
    if had_files && crate::library::health::looks_unmounted(&to.root).unwrap_or(true) {
        return Err(Refused::Conflict(
            "that library's folder is missing or empty; its share may not be mounted".into(),
        ));
    }
    let target = to.dir.join(&to.name);
    let there = || Refused::Conflict("a file by that name is in the library already".into());
    if target.symlink_metadata().is_ok() {
        return Err(there());
    }
    let made: Vec<PathBuf> = to
        .dir
        .ancestors()
        .take_while(|d| *d != to.root && !d.exists())
        .map(Path::to_path_buf)
        .collect();
    let cant = |why: String| {
        tracing::warn!(why, "couldn't add a book file");
        Refused::Conflict(
            "Melete couldn't write to that library; its log says why, for an admin".into(),
        )
    };
    let partial = to
        .dir
        .join(format!(".{}.{}.melete-part", to.name, &claim.seen.id[..8]));
    let size = claim.seen.size;
    let done = (|| {
        create_dirs(&to.dir).map_err(|stop| cant(format!("{stop:?}")))?;
        let root = to.root.canonicalize().map_err(|e| cant(e.to_string()))?;
        let dir = to.dir.canonicalize().map_err(|e| cant(e.to_string()))?;
        if !dir.starts_with(&root) {
            return Err(cant("its folder there leads outside the library".into()));
        }
        let space = crate::disk::space(&to.dir).map_err(|e| cant(e.to_string()))?;
        if space.free <= size || space.nearly_full() {
            return Err(Refused::Full);
        }
        copy(&claim.path, &partial).map_err(|e| cant(e.to_string()))?;
        move_without_replacing(&partial, &target).map_err(|why| {
            if target.symlink_metadata().is_ok() {
                there()
            } else {
                cant(why)
            }
        })
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(&partial);
        // Only the ones made here, and only while they're empty.
        for dir in &made {
            let _ = std::fs::remove_dir(dir);
        }
    }
    done
}

/// Copies `from` to the new file `to`, written through to the disk, readable as a library's
/// files are.
fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut reading = std::fs::File::open(from)?;
    let mut writing = std::fs::File::create_new(to)?;
    std::io::copy(&mut reading, &mut writing)?;
    writing.set_permissions(std::fs::Permissions::from_mode(0o664))?;
    writing.sync_all()
}
