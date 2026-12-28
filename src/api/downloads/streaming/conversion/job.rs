//! Request at most two TS files. Only serve a cut the helper has already
//! renamed into place and listed in its atomically published playlist.
use super::{Audio, Clip, MediaSource, Reader, SECOND, STEP, command};
use crate::probe::pieria::source::{Budget, exchange_part};
use std::{os::unix::fs::PermissionsExt, path::Path, time::Duration};

const LIMIT: u64 = 12 * 1024 * 1024;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    segments: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Api {
    Cpu,
    Vaapi,
}

impl Api {
    fn setting(value: Option<&str>) -> Self {
        match value {
            Some("vaapi") => Self::Vaapi,
            _ => Self::Cpu,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Vaapi => "vaapi",
        }
    }
}

enum Outcome {
    Cut(Vec<u8>),
    Unsupported,
}

pub(super) async fn segment(
    helper: &Path,
    reader: &Reader<'_>,
    clip: &Clip,
    n: u64,
) -> Option<Vec<u8>> {
    let api = Api::setting(std::env::var("MELETE_PIERIA_PREVIEW_API").ok().as_deref());
    convert(helper, reader, clip, n, api, async {
        reader.login.check().await.ok()
    })
    .await
}

async fn convert(
    helper: &Path,
    source: &dyn MediaSource,
    clip: &Clip,
    n: u64,
    api: Api,
    recheck: impl Future<Output = Option<()>>,
) -> Option<Vec<u8>> {
    let mut budget = Budget::default();
    if api == Api::Vaapi {
        match attempt(helper, source, clip, n, api, &mut budget).await? {
            Outcome::Cut(bytes) => return Some(bytes),
            Outcome::Unsupported => recheck.await?,
        }
    }
    match attempt(helper, source, clip, n, Api::Cpu, &mut budget).await? {
        Outcome::Cut(bytes) => Some(bytes),
        Outcome::Unsupported => None,
    }
}

async fn attempt(
    helper: &Path,
    source: &dyn MediaSource,
    clip: &Clip,
    n: u64,
    api: Api,
    budget: &mut Budget,
) -> Option<Outcome> {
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
    let mut child = conversion_command(helper, dir.path(), clip, api, &starts, first)
        .spawn()
        .ok()?;
    let pipe = exchange_part(
        source,
        child.stdin.take()?,
        child.stdout.take()?,
        64,
        budget,
    );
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
            let reply = result.ok()?;
            let status = child.wait().await.ok()?;
            let Some(json) = reply else {
                // Pieria creates hls before decoding. Only an explicit unsupported
                // exit with no output at all can try again in a fresh directory.
                if status.code() == Some(4)
                    && tokio::fs::read_dir(&hls).await.ok()?.next_entry().await.ok()?.is_none()
                {
                    return Some(Outcome::Unsupported);
                }
                return None;
            };
            let receipt: Receipt = serde_json::from_slice(&json).ok()?;
            if !status.success() || receipt.segments != if last {1} else {2} {
                return None;
            }
        }
        () = published, if !last => {
            // Only the next cut remains. If the child has already left,
            // require its receipt instead of treating a failure as a cut.
            if let Some(status) = child.try_wait().ok()? {
                if !status.success() {return None;}
                let receipt: Receipt = serde_json::from_slice(&pipe.await.ok()??).ok()?;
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
    Some(Outcome::Cut(data))
}

fn conversion_command(
    helper: &Path,
    dir: &Path,
    clip: &Clip,
    api: Api,
    starts: &[String],
    first: u64,
) -> tokio::process::Command {
    let mut cmd = command(helper);
    cmd.current_dir(dir).arg("transcode-source");
    if clip.audio == Audio::BatchedCopy {
        cmd.arg("--batch-reads");
    }
    cmd.args([
        "--video",
        "0",
        "--codec",
        "h264",
        "--api",
        api.name(),
        "--encoder",
        api.name(),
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
    if clip.audio != Audio::None {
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
    cmd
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

    #[test]
    fn group_only_requested_audio_copies_on_both_encoders() {
        for api in [Api::Cpu, Api::Vaapi] {
            for audio in [Audio::None, Audio::Copy, Audio::BatchedCopy] {
                let clip = Clip {
                    duration: STEP * 2,
                    audio,
                    scale: None,
                    quality: super::super::Quality::Low,
                };
                let cmd = conversion_command(
                    Path::new("helper"),
                    Path::new("private"),
                    &clip,
                    api,
                    &["0".to_string()],
                    0,
                );
                let args: Vec<_> = cmd
                    .as_std()
                    .get_args()
                    .map(|arg| arg.to_str().unwrap())
                    .collect();
                assert_eq!(args[0], "transcode-source");
                assert_eq!(args[1] == "--batch-reads", audio == Audio::BatchedCopy);
                assert_eq!(args.contains(&"--batch-reads"), audio == Audio::BatchedCopy);
                assert_eq!(
                    args.ends_with(&["--audio", "1", "--audio-codec", "copy"]),
                    audio != Audio::None
                );
                assert!(!args.contains(&"private"));
            }
        }
    }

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

    #[test]
    fn only_an_explicit_server_choice_uses_hardware() {
        for input in [
            None,
            Some(""),
            Some("auto"),
            Some("VAAPI"),
            Some("vaapi "),
            Some("vaapi --device 0"),
        ] {
            assert_eq!(Api::setting(input).name(), "cpu");
        }
        assert_eq!(Api::setting(Some("vaapi")).name(), "vaapi");
    }

    async fn trial(api: Api, refusal: &str, valid: bool, ok: bool, expected: &[&str]) {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("helper");
        let file = dir.path().join("private");
        std::fs::write(&file, b"x").unwrap();
        let source = crate::media_source::local(&file).await.unwrap();
        let body = r#"#!/bin/sh
set -eu
dd bs=8 count=1 of=/dev/null 2>/dev/null
mkdir hls
echo "$7" >> "$0.calls"
echo "$PWD" >> "$0.folders"
test "$*" = "transcode-source --video 0 --codec h264 --api $7 --encoder $7 --format ts --starts 0,4000000000 --from 1 --scale 640x360 --audio 1 --audio-codec copy"
test -z "${MELETE_PIERIA_PREVIEW_API-}"
if test "$7" = vaapi; then
    REFUSAL
fi
printf '#EXTM3U\n#EXTINF:4.000000,\nseg1.ts\n' > hls/segments.m3u8
{ printf '\107'; dd if=/dev/zero bs=187 count=1 2>/dev/null; } > hls/seg1.ts
printf 'J{"segments":1}'
"#;
        std::fs::write(&script, body.replace("REFUSAL", refusal)).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
        let clip = Clip {
            duration: STEP * 2,
            audio: Audio::Copy,
            scale: Some([640, 360]),
            quality: super::super::Quality::Low,
        };
        let cut = convert(&script, source.as_ref(), &clip, 1, api, async {
            valid.then_some(())
        })
        .await;
        assert_eq!(cut.map(|v| v.len()), ok.then_some(188), "{refusal}");
        let calls = std::fs::read_to_string(script.with_extension("calls")).unwrap();
        assert_eq!(calls.lines().collect::<Vec<_>>(), expected, "{refusal}");
        let dirs = std::fs::read_to_string(script.with_extension("folders")).unwrap();
        assert_eq!(
            dirs.lines().collect::<std::collections::HashSet<_>>().len(),
            expected.len()
        );
        assert!(dirs.lines().all(|dir| !Path::new(dir).exists()));
    }

    #[tokio::test]
    async fn reuse_the_cut_settings_only_after_a_clean_refusal_and_a_fresh_login_check() {
        trial(Api::Cpu, "exit 4", true, true, &["cpu"]).await;
        trial(Api::Vaapi, ":", true, true, &["vaapi"]).await;
        trial(Api::Vaapi, "exit 4", true, true, &["vaapi", "cpu"]).await;
        trial(Api::Vaapi, "exit 4", false, false, &["vaapi"]).await;
    }

    #[tokio::test]
    async fn interrupted_corrupt_and_partial_jobs_never_retry() {
        for refusal in [
            "exit 2",
            "exit 3",
            "exit 5",
            "exit 0",
            "printf R; exit 4",
            "printf J; exit 4",
            "printf X; exit 4",
            "touch hls/seg1.ts.part; exit 4",
            "rmdir hls; exit 4",
        ] {
            trial(Api::Vaapi, refusal, true, false, &["vaapi"]).await;
        }
    }
}
