//! Request at most two TS files. Only serve a cut the helper has already
//! renamed into place and listed in its atomically published playlist.
use super::{Clip, MediaSource, SECOND, STEP, command, exchange};
use std::{os::unix::fs::PermissionsExt, path::Path, time::Duration};

const LIMIT: u64 = 12 * 1024 * 1024;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    segments: u64,
}

pub(super) async fn segment(
    helper: &Path,
    source: &dyn MediaSource,
    clip: &Clip,
    n: u64,
) -> Option<Vec<u8>> {
    let dir = tempfile::Builder::new()
        .prefix("melete-preview-")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .ok()?;
    let hls = dir.path().join("hls");
    let first = u64::from(n != 0);
    let last = n + 1 == clip.count();
    let mut starts = vec!["0".to_owned()];
    if n != 0 {
        starts.push((n * STEP).to_string());
    }
    if !last {
        starts.push(((n + 1) * STEP).to_string());
    }
    let mut cmd = command(helper);
    cmd.current_dir(dir.path()).args([
        "transcode-source",
        "--video",
        "0",
        "--codec",
        "h264",
        "--api",
        "cpu",
        "--encoder",
        "cpu",
        "--format",
        "ts",
        "--starts",
        &starts.join(","),
        "--from",
        &first.to_string(),
    ]);
    if let Some([w, h]) = clip.scale {
        cmd.args(["--scale", &format!("{w}x{h}")]);
    }
    if clip.audio {
        cmd.args(["--audio", "1", "--audio-codec", "copy"]);
    }
    // SAFETY: the Linux child makes only a resource-limit system call
    // with stack data. No allocation, locking or access to parent state.
    unsafe {
        cmd.pre_exec(|| {
            let cap = libc::rlimit64 {
                rlim_cur: LIMIT,
                rlim_max: LIMIT,
            };
            if libc::syscall(
                libc::SYS_prlimit64,
                0,
                libc::RLIMIT_FSIZE,
                &cap,
                std::ptr::null::<libc::rlimit64>(),
            ) != 0
            {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = cmd.spawn().ok()?;
    let pipe = exchange(source, child.stdin.take()?, child.stdout.take()?, 64);
    tokio::pin!(pipe);
    let expected = if last { clip.duration - n * STEP } else { STEP };
    let published = async {
        loop {
            tokio::time::sleep(Duration::from_millis(40)).await;
            if ready(&hls, first, expected).await {
                break;
            }
        }
    };
    tokio::select! {
        biased;
        result = &mut pipe => {
            let receipt: Receipt = serde_json::from_slice(&result.ok()?).ok()?;
            if !child.wait().await.ok()?.success() || receipt.segments != if last {1} else {2} {
                return None;
            }
        }
        () = published, if !last => {
            // Only the next cut remains. If the child has already left,
            // require its receipt instead of treating a failure as a cut.
            if let Some(status) = child.try_wait().ok()? {
                if !status.success() {return None;}
                let receipt: Receipt = serde_json::from_slice(&pipe.await.ok()?).ok()?;
                if receipt.segments != 2 {return None;}
            } else {
                child.kill().await.ok()?;
            }
        }
    }
    if !ready(&hls, first, expected).await {
        return None;
    }
    let data = read(&hls.join(format!("seg{first}.ts")), LIMIT).await?;
    let (packets, tail) = data.as_chunks::<188>();
    if packets.is_empty() || !tail.is_empty() || packets.iter().any(|p| p[0] != 0x47) {
        return None;
    }
    Some(data)
}

async fn read(path: &Path, max: u64) -> Option<Vec<u8>> {
    let file = crate::media_source::local(path).await.ok()?;
    if file.size() == 0 || file.size() > max {
        return None;
    }
    let mut data = Vec::new();
    while (data.len() as u64) < file.size() {
        let length = crate::media_source::MAX_READ.min(file.size() as usize - data.len());
        let bytes = file.read_at(data.len() as u64, length).await.ok()?;
        if bytes.len() != length {
            return None;
        }
        data.extend(bytes);
    }
    Some(data)
}

async fn ready(dir: &Path, first: u64, expected: u64) -> bool {
    let Some(data) = read(&dir.join("segments.m3u8"), 4096).await else {
        return false;
    };
    let Ok(text) = std::str::from_utf8(&data) else {
        return false;
    };
    let mut lines = text.lines().skip_while(|s| !s.starts_with("#EXTINF:"));
    let Some(seconds) = lines
        .next()
        .and_then(|s| s.strip_prefix("#EXTINF:"))
        .and_then(|s| s.strip_suffix(','))
        .and_then(|s| s.parse::<f64>().ok())
    else {
        return false;
    };
    (seconds - expected as f64 / SECOND as f64).abs() < 0.1
        && lines.next() == Some(format!("seg{first}.ts").as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_the_expected_completed_cut_can_be_served() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("segments.m3u8");
        for (entry, expected) in [
            ("#EXTINF:4.000000,\nseg1.ts\n", true),
            ("#EXTINF:4.000000,\nseg1.ts.part\n", false),
            ("#EXTINF:4.000000,\n../seg1.ts\n", false),
            ("#EXTINF:4.000000,\nseg0.ts\n", false),
            ("#EXTINF:3.200000,\nseg1.ts\n", false),
            ("#EXTINF:NaN,\nseg1.ts\n", false),
        ] {
            std::fs::write(&path, format!("#EXTM3U\n{entry}")).unwrap();
            assert_eq!(ready(dir.path(), 1, STEP).await, expected);
        }
        let link = dir.path().join("part");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(read(&link, 4096).await.is_none());
        assert!(read(&path, 2).await.is_none());
    }
}
