//! Opening a file someone sent, to see that it's what its name says and what it says it is.

use super::*;
use crate::books::{Role, epub, naming, pdf};

/// A file as received: what it is, by its own details, or else by its name.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Seen {
    /// Its id, to add it or drop it by.
    pub id: String,
    /// Which libraries may take it: "book", "comic", or "either" for a PDF.
    pub kind: &'static str,
    /// epub, pdf, cbz, cbr or cb7.
    pub format: &'static str,
    /// Its size in bytes.
    pub size: u64,
    /// The book's title, or the volume's own.
    pub title: Option<String>,
    /// Who wrote it.
    pub author: Option<String>,
    /// The series it's of.
    pub series: Option<String>,
    /// Its place in the series.
    pub volume: Option<String>,
}

/// The format a file's name says, or why it isn't taken.
pub(super) fn format_of(name: &str) -> Result<&'static str, String> {
    let extension = name.rsplit_once('.').map(|(_, e)| e.to_lowercase());
    let taken = formats();
    let format = taken.iter().find(|f| extension.as_deref() == Some(f));
    format.copied().ok_or_else(|| {
        let names: Vec<String> = taken.iter().map(|f| f.to_uppercase()).collect();
        let (last, others) = names.split_last().map_or(("", &[][..]), |(l, o)| (l, o));
        format!("only {} and {last} files can be added", others.join(", "))
    })
}

fn said(text: Option<String>) -> Option<String> {
    text.map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|t| !t.is_empty())
}

/// Opens the file at `path`, sent as `name`: what it is, or why it isn't taken. Its id and size
/// are the caller's to fill in.
pub(super) async fn look(
    path: &Path,
    name: &str,
    format: &'static str,
) -> anyhow::Result<Result<Seen, String>> {
    let (path, name) = (path.to_path_buf(), name.to_owned());
    tokio::task::spawn_blocking(move || {
        // Whether its first bytes are its kind's at all, and nothing that could be run.
        if let Some(wrong) = crate::contents::wrong(&name, &path)? {
            return Ok(Err(wrong.why));
        }
        let seen = match format {
            "epub" => of_epub(&path, &name),
            "pdf" => of_pdf(&path, &name),
            _ => of_comic(&path, &name, format),
        };
        // An error may name the file it's about, which is the sender's under another name.
        Ok(seen.map_err(|why| why.replace(&*path.to_string_lossy(), &name)))
    })
    .await?
}

fn of_epub(path: &Path, name: &str) -> Result<Seen, String> {
    let read = epub::read(path).map_err(|err| format!("this EPUB can't be read: {err:#}"))?;
    if read.drm {
        return Err("this EPUB is copy protected, so nothing here could open it".into());
    }
    let named = naming::book(name);
    let author = read.creators.into_iter().find(|(r, _)| *r == Role::Author);
    Ok(Seen {
        id: String::new(),
        kind: "book",
        format: "epub",
        size: 0,
        title: said(read.title).or_else(|| said(Some(named.title))),
        author: said(author.map(|(_, name)| name)),
        series: said(read.series),
        volume: read.series_number.map(|n| n.text),
    })
}

fn of_pdf(path: &Path, name: &str) -> Result<Seen, String> {
    let unread = |err: anyhow::Error| format!("this PDF can't be read: {err:#}");
    let bytes = pdf::read(path).map_err(unread)?;
    if pdf::encrypted(&bytes) {
        return Err("this PDF is locked, so nothing here could open it".into());
    }
    let (title, author) = match pdf::renderer() {
        Some(renderer) => pdf::info(renderer, bytes).map_err(unread)?,
        None => (None, None),
    };
    let named = naming::comic(name, false);
    Ok(Seen {
        id: String::new(),
        kind: "either",
        format: "pdf",
        size: 0,
        title: said(title).or_else(|| said(Some(named.title))),
        author: said(author),
        series: said(named.series),
        volume: named.number.map(|n| n.text),
    })
}

fn of_comic(path: &Path, name: &str, format: &'static str) -> Result<Seen, String> {
    let read = crate::library::books::comic_says(path)
        .map_err(|err| format!("this comic can't be read: {err:#}"))?;
    let named = naming::comic(name, false);
    Ok(Seen {
        id: String::new(),
        kind: "comic",
        format,
        size: 0,
        title: said(Some(read.title)),
        author: None,
        series: said(read.series).or_else(|| said(named.series)),
        volume: read.number.or(named.number).map(|n| n.text),
    })
}
