//! Comics on Soulseek. Each comic file a user shares is a result of its own, as an ebook is,
//! checked by its name and then with the folders above it ("Berserk" / "Volume 03.cbz"). Where
//! two or more files of one user's folder are accepted as single wanted volumes, the folder is
//! offered too, holding only those files (the best-ranked of each volume), so one download
//! brings them all. A file of several volumes is only ever offered on its own.

use super::Candidate;
use crate::book_release::Decision;
use crate::books::naming::Number;
use crate::soulseek::Source;

/// Comic files a result can be.
pub(super) const EXTENSIONS: &[&str] = &["cbz", "cbr", "cb7", "pdf"];

/// A folder's result: its name, and the decision its volumes make together.
fn folder_result(
    folder: &str,
    chosen: &[&(Candidate, String, Decision)],
) -> (Candidate, String, Decision) {
    let first = &chosen[0].0;
    let mut volumes: Vec<String> = chosen
        .iter()
        .map(|(_, _, d)| d.volumes[0].clone())
        .collect();
    volumes.sort_by(|a, b| number(a).total_cmp(&number(b)));
    let format = chosen[0].2.format;
    let decision = Decision {
        accepted: true,
        format: format.filter(|f| chosen.iter().all(|(_, _, d)| d.format == Some(*f))),
        rank: chosen.iter().filter_map(|(_, _, d)| d.rank).min(),
        coloured: chosen.iter().all(|(_, _, d)| d.coloured),
        volumes: volumes.clone(),
        reasons: Vec::new(),
        fallback: chosen.iter().any(|(_, _, d)| d.fallback),
    };
    let own = crate::soulseek::parts(folder)
        .last()
        .copied()
        .unwrap_or_default()
        .to_owned();
    let name = format!("{own} (volumes {})", volumes.join(", "));
    let candidate = Candidate {
        source: Source {
            username: first.source.username.clone(),
            folder: folder.to_owned(),
            files: chosen
                .iter()
                .flat_map(|(c, _, _)| c.source.files.clone())
                .collect(),
        },
        names: vec![name.clone()],
        free_slot: first.free_slot,
        queue_length: first.queue_length,
        upload_speed: first.upload_speed,
    };
    (candidate, name, decision)
}

/// A volume's or chapter's number, for ordering.
fn number(text: &str) -> f64 {
    Number::parse(text.trim_start_matches('c')).map_or(f64::MAX, |n| n.value)
}

/// The folders offered whole, from the decided one-file results: each user's folder where two
/// or more accepted files are each one wanted volume, holding the best-ranked file of each
/// (one that's taken only as black and white for a coloured manga after any that isn't).
pub(super) fn folders(
    decided: &[(Candidate, String, Decision)],
) -> Vec<(Candidate, String, Decision)> {
    let mut keys: Vec<(&str, &str)> = Vec::new();
    for (candidate, _, decision) in decided {
        let key = (
            candidate.source.username.as_str(),
            candidate.source.folder.as_str(),
        );
        if decision.accepted && decision.volumes.len() == 1 && !keys.contains(&key) {
            keys.push(key);
        }
    }
    let mut found = Vec::new();
    for (user, folder) in keys {
        let mut best: Vec<&(Candidate, String, Decision)> = Vec::new();
        for one in decided.iter().filter(|(c, _, d)| {
            d.accepted
                && d.volumes.len() == 1
                && c.source.username == user
                && c.source.folder == folder
        }) {
            let score = |d: &Decision| (!d.fallback, d.rank.unwrap_or(-1));
            match best.iter_mut().find(|b| b.2.volumes == one.2.volumes) {
                Some(kept) if score(&one.2) > score(&kept.2) => *kept = one,
                Some(_) => {}
                None => best.push(one),
            }
        }
        if best.len() > 1 {
            found.push(folder_result(folder, &best));
        }
    }
    found
}

#[cfg(test)]
mod tests;
