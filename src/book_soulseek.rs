//! Searching Soulseek for a wanted ebook or audiobook. An ebook is one file, as a song is: each
//! ebook file a user shares is one result. An audiobook is a folder of audio files (disc folders
//! folded into it), as an album is; a folder holding several M4B files is offered whole and each
//! M4B on its own too, as one M4B is often the whole book. A result's name is checked with the
//! book release rules, first by its own name and then with the folders above it ("Frank Herbert"
//! / "Dune.epub"), and an audiobook folder's format by its files. A comic is a file, and a
//! folder of accepted volumes is offered whole too ([`comics`]).

use std::collections::BTreeMap;

use crate::book_release::{self, Decision, Rules, Wanted};
use crate::slskd::{File, Response};
use crate::soulseek::{self, DISC, Fetch, Outcome, Source};

mod comics;

/// Ebook files a result can be: MOBI and AZW3 are listed so they're shown refused by name.
const EBOOK_EXTENSIONS: &[&str] = &["epub", "pdf", "mobi", "prc", "azw3", "azw"];
/// Audio files an audiobook folder is made of.
const AUDIOBOOK_EXTENSIONS: &[&str] = &["m4b", "mp3", "m4a", "aac", "flac", "ogg", "opus"];
/// Results that aren't the book are kept up to this many, to show why nothing fit.
pub const KEEP_MISFITS: usize = 25;

/// One user's ebook file or audiobook folder.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    /// Whom to fetch what from.
    pub source: Source,
    /// The names it's checked by, its own first, then with the folders above it.
    pub names: Vec<String>,
    /// Whether the user has an upload slot free now.
    pub free_slot: bool,
    /// How many downloads the user has queued.
    pub queue_length: i64,
    /// The user's upload speed, in bytes a second.
    pub upload_speed: i64,
}

impl Candidate {
    /// The bytes to fetch.
    pub fn size(&self) -> i64 {
        self.source.files.iter().map(|f| f.size).sum()
    }
}

/// What asking slskd for a book gave: how it went, and each result kept with the name it was
/// checked by and its decision.
pub struct Found {
    /// How asking went.
    pub outcome: Outcome,
    /// Every accepted result, and the first [`KEEP_MISFITS`] refused ones.
    pub results: Vec<(Candidate, String, Decision)>,
}

/// Decides slskd's answer for `wanted`.
pub fn found(answer: anyhow::Result<Vec<Response>>, wanted: &Wanted, rules: &Rules) -> Found {
    let responses = match answer {
        Ok(responses) => responses,
        Err(err) => {
            return Found {
                outcome: Outcome {
                    results: 0,
                    error: Some(format!("{err:#}")),
                },
                results: Vec::new(),
            };
        }
    };
    let mut found: Vec<(Candidate, String, Decision)> = candidates(&responses, &wanted.kind)
        .into_iter()
        .map(|candidate| {
            let (name, decision) = decide(&candidate, wanted, rules);
            (candidate, name, decision)
        })
        .collect();
    if wanted.kind == "comic" {
        let folders = comics::folders(&found);
        found.splice(0..0, folders);
    }
    let outcome = Outcome {
        results: found.len(),
        error: None,
    };
    let mut misfits = 0;
    let results = found
        .into_iter()
        .filter_map(|(candidate, name, decision)| {
            if !decision.accepted {
                misfits += 1;
                if misfits > KEEP_MISFITS {
                    return None;
                }
            }
            Some((candidate, name, decision))
        })
        .collect();
    Found { outcome, results }
}

/// The name a result is checked by and its decision: the first of its names accepted, else the
/// first that names the author or series (its reason says more than one that never found it),
/// else its own name.
fn decide(candidate: &Candidate, wanted: &Wanted, rules: &Rules) -> (String, Decision) {
    let mut tried: Vec<(String, Decision)> = Vec::new();
    for name in &candidate.names {
        let decision = book_release::decide(name, wanted, rules);
        if decision.accepted {
            return (name.clone(), decision);
        }
        tried.push((name.clone(), decision));
    }
    let pick = tried
        .iter()
        .position(|(_, d)| {
            !d.reasons.first().is_some_and(|r| {
                r.starts_with("it doesn't name the author")
                    || r.starts_with("it doesn't name the series")
            })
        })
        .unwrap_or(0);
    if tried.is_empty() {
        let decision = book_release::decide("", wanted, rules);
        return (String::new(), decision);
    }
    tried.swap_remove(pick)
}

fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default()
}

/// Whether a path has a part that's hidden, a Mac's copy, or a sample.
fn skipped(parts: &[&str]) -> bool {
    parts.iter().any(|p| {
        p.starts_with('.')
            || ["sample", "samples", "__macosx"].contains(&p.to_ascii_lowercase().as_str())
    })
}

/// `own`, then with up to two of the folders above it ahead of it, nearest first, leaving out
/// share roots ("@@books").
fn names(own: &str, folders: &[&str]) -> Vec<String> {
    let above: Vec<&str> = folders
        .iter()
        .rev()
        .filter(|f| !f.starts_with("@@"))
        .take(2)
        .copied()
        .collect();
    let mut names = vec![own.to_owned()];
    let mut name = own.to_owned();
    for folder in above {
        name = format!("{folder} - {name}");
        names.push(name.clone());
    }
    names
}

/// One file as a result of its own: an ebook, or an M4B.
fn one_file(response: &Response, file: &File, parts: &[&str]) -> Candidate {
    let separator = if file.filename.contains('\\') {
        "\\"
    } else {
        "/"
    };
    let (name, folders) = parts
        .split_last()
        .map_or(("", &parts[..0]), |(n, f)| (*n, f));
    Candidate {
        source: Source {
            username: response.username.clone(),
            folder: folders.join(separator),
            files: vec![Fetch {
                filename: file.filename.clone(),
                size: file.size,
            }],
        },
        names: names(name, folders),
        free_slot: response.has_free_upload_slot,
        queue_length: response.queue_length,
        upload_speed: response.upload_speed,
    }
}

/// The format a folder's audio files are all in, as release names say it ("M4B").
fn format_of(files: &[&File]) -> Option<&'static str> {
    let mut extensions: Vec<String> = files.iter().map(|f| extension(&f.filename)).collect();
    extensions.dedup();
    match extensions.as_slice() {
        [one] => book_release::FORMATS
            .iter()
            .find(|(_, names)| names.contains(&one.as_str()))
            .map(|(format, _)| *format),
        _ => None,
    }
}

/// A user's audiobook folders, keyed by the folder's parts: each folder's audio files, disc
/// folders folded into their parent.
fn audiobook_folders(response: &Response) -> BTreeMap<Vec<&str>, Vec<&File>> {
    let mut folders: BTreeMap<Vec<&str>, Vec<&File>> = BTreeMap::new();
    for file in &response.files {
        let parts = soulseek::parts(&file.filename);
        let Some((name, folder)) = parts.split_last() else {
            continue;
        };
        if skipped(&parts) || !AUDIOBOOK_EXTENSIONS.contains(&extension(name).as_str()) {
            continue;
        }
        let mut folder = folder.to_vec();
        if folder.len() > 1 && folder.last().is_some_and(|f| DISC.is_match(f)) {
            folder.pop();
        }
        if !folder.is_empty() {
            folders.entry(folder).or_default().push(file);
        }
    }
    folders
}

/// Every ebook or comic file, or every audiobook folder and M4B, in the answers, best placed
/// to send first: a free upload slot, then the shortest queue, then the fastest.
pub fn candidates(responses: &[Response], kind: &str) -> Vec<Candidate> {
    let mut found = Vec::new();
    for response in responses {
        if kind == "book" || kind == "comic" {
            let extensions = if kind == "book" {
                EBOOK_EXTENSIONS
            } else {
                comics::EXTENSIONS
            };
            for file in &response.files {
                let parts = soulseek::parts(&file.filename);
                let taken = parts
                    .last()
                    .is_some_and(|n| extensions.contains(&extension(n).as_str()));
                if taken && !skipped(&parts) {
                    found.push(one_file(response, file, &parts));
                }
            }
            continue;
        }
        for (folder, files) in audiobook_folders(response) {
            let separator = if files[0].filename.contains('\\') {
                "\\"
            } else {
                "/"
            };
            let own = match format_of(&files) {
                Some(format) => format!("{} {format}", folder[folder.len() - 1]),
                None => folder[folder.len() - 1].to_owned(),
            };
            found.push(Candidate {
                source: Source {
                    username: response.username.clone(),
                    folder: folder.join(separator),
                    files: files
                        .iter()
                        .map(|f| Fetch {
                            filename: f.filename.clone(),
                            size: f.size,
                        })
                        .collect(),
                },
                names: names(&own, &folder[..folder.len() - 1]),
                free_slot: response.has_free_upload_slot,
                queue_length: response.queue_length,
                upload_speed: response.upload_speed,
            });
            let m4b: Vec<&&File> = files
                .iter()
                .filter(|f| extension(&f.filename) == "m4b")
                .collect();
            if m4b.len() > 1 {
                for file in m4b {
                    found.push(one_file(response, file, &soulseek::parts(&file.filename)));
                }
            }
        }
    }
    found.sort_by(|a, b| {
        b.free_slot
            .cmp(&a.free_slot)
            .then(a.queue_length.cmp(&b.queue_length))
            .then(b.upload_speed.cmp(&a.upload_speed))
    });
    found
}

#[cfg(test)]
mod tests;
