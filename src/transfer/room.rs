//! Whether the library's disk has room for a download, looked at before anything is copied.

use super::*;

/// Room left free on the library's disk when a download has been copied to it.
const SPARE: u64 = 1024 * 1024 * 1024;

/// Waits when the library's disk hasn't room for what's still to be copied: starting would fill
/// the disk to the last byte and stop there, for whatever else writes to it too.
pub(super) async fn enough_room(plan: &Plan, id: i64, placed: &[String]) -> Result<(), Stop> {
    let mut left = Vec::new();
    for file in &plan.files {
        let dir = plan.dir.join(&file.folder);
        if !placed.contains(&dir.join(&file.name).to_string_lossy().into_owned()) {
            left.push((partial_path(&dir, &file.name, id)?, file.size));
        }
    }
    let (needed, free) = blocking_in(&plan.root, {
        // The folder may not be made yet.
        let dir = plan.dir.clone();
        move || {
            let needed = left.iter().map(|(partial, size)| {
                let had = std::fs::symlink_metadata(partial).map_or(0, |m| m.len());
                size.saturating_sub(had)
            });
            let needed = needed.sum::<u64>();
            let there = dir.ancestors().find(|d| d.exists()).unwrap_or(&dir);
            Ok((needed, crate::disk::space(there)?.free))
        }
    })
    .await?;
    if needed == 0 || needed.saturating_add(SPARE) <= free {
        return Ok(());
    }
    tracing::warn!(
        download = id,
        needed,
        free,
        "not enough room to copy a download home"
    );
    Err(Stop::Wait(format!(
        "waiting for room: it needs {} more, and the library's disk has {} free; the copy starts \
         once there's room",
        gigabytes(needed + SPARE),
        gigabytes(free)
    )))
}

fn gigabytes(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}
