//! Checking what's inside a download's files before any is put in place ([`crate::contents`]).
//! One that carries a program, a shortcut or a script beside the media, or whose video, music,
//! book or picture is really something that could be run, is held for an admin: nothing of it is
//! in the library, and it isn't passed over silently for another. A subtitle or a cover that's
//! merely not one is left out, and the rest comes home.

use super::*;
use crate::contents::{self, Wrong};

/// What a download left out as it came home, each said in plain words.
#[derive(Debug, Default)]
pub(super) struct Left {
    /// Videos that may be another episode, and why.
    pub(super) other: Vec<String>,
    /// Subtitles and covers that aren't, and where each would have gone.
    pub(super) broken: Vec<(PathBuf, String)>,
}

impl Left {
    /// `note`, how the download came home, with what was left out.
    pub(super) fn said(&self, note: String) -> String {
        let mut said = note;
        if !self.other.is_empty() {
            said.push_str(&format!(
                ", except what may be another episode: {}",
                self.other.join("; ")
            ));
        }
        if !self.broken.is_empty() {
            let why: Vec<&str> = self.broken.iter().map(|(_, why)| why.as_str()).collect();
            said.push_str(&format!("; {}", left_out(&why.join("; "))));
        }
        said
    }

    /// Takes what was left out from the plan, for the steps that go by what was placed.
    pub(super) fn take_from(&self, plan: &mut Plan) {
        let dir = plan.dir.clone();
        plan.files.retain(|f| {
            let target = dir.join(&f.folder).join(&f.name);
            !self.broken.iter().any(|(left, _)| *left == target)
        });
    }
}

/// How what was left out as broken is said.
pub(crate) fn left_out(why: &str) -> String {
    format!("left out: {why}")
}

/// Whether an admin said to import download `id` whatever it holds.
pub(crate) async fn let_through(pool: &SqlitePool, id: i64) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT import_anyway FROM downloads WHERE id = ?")
        .bind(id)
        .fetch_one(pool)
        .await
}

/// Why a download's list of files needs an admin's look: the programs, shortcuts and scripts in
/// it. None of them would be fetched, but media that comes with one is seldom what it says.
pub(super) fn risky_files(row: &Row) -> Option<String> {
    let files: Vec<TorrentFile> = serde_json::from_str(row.files.as_deref()?).ok()?;
    contents::risky_beside(files.iter().map(|f| (f.path.as_str(), f.size)))
}

/// What's wrong with one copied file, by its name in the library; None when nothing is.
async fn wrong(name: &str, partial: &Path) -> Result<Option<Wrong>, Stop> {
    let (named, at) = (name.to_owned(), partial.to_path_buf());
    blocking_in(partial, move || {
        contents::wrong(&named, &at)
            .map_err(|err| Stop::Retry(format!("checking what {named} is: {err}")))
    })
    .await
}

/// Whether media with this wrong with it is held: anything that could be run, and anything but
/// a subtitle or a cover, which the rest can do without.
fn holds(name: &str, wrong: &Wrong) -> bool {
    wrong.risky || !(has_extension(name, SUBTITLES) || has_extension(name, IMAGE_EXTENSIONS))
}

/// Checks what each copied file is, taking the subtitles and covers that aren't out of `staged`
/// (their part files deleted) into `left`.
///
/// # Errors
///
/// Held, when one is something that could be run or isn't the media its name says.
pub(super) async fn check(
    pool: &SqlitePool,
    id: i64,
    staged: Vec<Staged>,
    left: &mut Left,
) -> Result<Vec<Staged>, Halted> {
    let mut kept = Vec::with_capacity(staged.len());
    let mut out = Vec::new();
    for file in staged {
        // One an earlier try placed was checked then.
        let Some(partial) = file.partial.as_deref() else {
            kept.push(file);
            continue;
        };
        match wrong(&file.name, partial).await? {
            None => kept.push(file),
            Some(wrong) if holds(&file.name, &wrong) => return Err(Halted::Held(wrong.why)),
            Some(wrong) => {
                left.broken.push((file.target.clone(), wrong.why));
                out.push(file);
            }
        }
    }
    drop_staged(pool, id, &out).await;
    Ok(kept)
}

/// Checks what each file of a plan is where slskd left it, before any is copied: a cover that
/// isn't one is taken out of the plan, and answered with why.
///
/// # Errors
///
/// Held, when a track isn't music, or anything is something that could be run.
pub(crate) async fn check_local(plan: &mut Plan) -> Result<Vec<String>, Halted> {
    let mut left = Vec::new();
    let mut kept = Vec::with_capacity(plan.files.len());
    for file in std::mem::take(&mut plan.files) {
        match wrong(&file.name, Path::new(&file.remote)).await? {
            None => kept.push(file),
            Some(wrong) if holds(&file.name, &wrong) => return Err(Halted::Held(wrong.why)),
            Some(wrong) => left.push(wrong.why),
        }
    }
    plan.files = kept;
    Ok(left)
}

/// Why the copy at `path` of a book's or comic's file `name` isn't one, in words that go with
/// the other reasons it's held for; None when it may be, or can't be read here, which reading
/// what it says about itself then tells.
pub(crate) async fn not_a_book(name: &str, path: &Path) -> Option<String> {
    let why = wrong(name, path).await.ok()??.why;
    Some(format!("it{}", why.strip_prefix(name).unwrap_or(&why)))
}

/// Deletes the part files of what isn't brought home after all.
pub(super) async fn drop_staged(pool: &SqlitePool, id: i64, out: &[Staged]) {
    let partials: Vec<String> = out
        .iter()
        .filter_map(|s| s.partial.as_ref())
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    if partials.is_empty() {
        return;
    }
    match delete_partials(pool, id, &partials).await {
        Ok((_, left)) if left.is_empty() => {}
        Ok((_, left)) => tracing::warn!(download = id, ?left, "left a set-aside file's part file"),
        Err(err) => tracing::warn!(
            download = id,
            error = format!("{err:#}"),
            "couldn't delete a set-aside file's part file"
        ),
    }
}

/// Whether a movie's or series' videos are opened though there's no running time to compare
/// with: always, except where an admin turned the check off for the title.
pub(super) async fn must_open(pool: &SqlitePool, row: &Row) -> sqlx::Result<bool> {
    let Some(title) = row.target().map(crate::runtime_checks::title_of) else {
        return Ok(false);
    };
    let said = crate::runtime_checks::override_for(pool, title).await?;
    Ok(!matches!(said, Some(None)))
}
