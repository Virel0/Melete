//! Live playback first: while a conversion runs for someone watching, background media work
//! (seek-bar previews, intros and credits, trailers' sound, Make room's compressing) starts no
//! new item, so the viewer's conversion has the GPU and the CPU to itself. What already runs
//! finishes, at the lowest priority ([`background`]).

use std::sync::{OnceLock, Weak};

use super::*;

/// The server's transcoder, which background work gives way to; tests make transcoders of
/// their own and never set it, so their background work never waits.
static SERVED: OnceLock<Weak<Transcoder>> = OnceLock::new();

/// The lowest priority a program can have.
const LOWEST_PRIORITY: libc::c_int = 19;

/// How often waiting background work looks again.
const LOOK_AGAIN: Duration = Duration::from_secs(5);

impl Transcoder {
    /// Makes this the transcoder background work gives way to; the server's, set once.
    pub fn put_viewers_first(self: &Arc<Self>) {
        let _ = SERVED.set(Arc::downgrade(self));
    }
}

/// `program` (ffmpeg), to be run for background work: at the lowest priority, so on a processor
/// that's busy it gets what watching leaves over. Measured on two cores, a conversion beside
/// other work takes 65 to 75% longer when both have the same priority, and about 10% when the
/// other has the lowest.
pub fn background(program: &Path) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(program);
    // SAFETY: between fork and exec it only makes one system call, which touches no memory. It
    // may always lower its own priority; should that be refused, the work runs as before.
    unsafe {
        command.pre_exec(|| {
            libc::setpriority(libc::PRIO_PROCESS, 0, LOWEST_PRIORITY);
            Ok(())
        });
    }
    command
}

/// Whether a conversion runs for someone watching now.
fn viewers_converting() -> bool {
    SERVED
        .get()
        .and_then(Weak::upgrade)
        .is_some_and(|t| t.busy())
}

/// Waits until no conversion runs for someone watching: background media work calls it before
/// starting each item.
pub async fn after_viewers() {
    while viewers_converting() {
        tokio::time::sleep(LOOK_AGAIN).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn background_work_runs_at_the_lowest_priority() {
        let dir = tempfile::tempdir().unwrap();
        // Field 19 of a process's own stat; `cut` has no space in its name to shift them.
        let out = background(Path::new("cut"))
            .args(["-d ", "-f19", "/proc/self/stat"])
            .output()
            .await
            .unwrap();
        assert!(out.status.success());
        assert_eq!(String::from_utf8(out.stdout).unwrap().trim(), "19");
        // A program that isn't there is said as before.
        let missing = background(&dir.path().join("none")).output().await;
        assert_eq!(missing.unwrap_err().kind(), std::io::ErrorKind::NotFound);
    }
}
