//! Where people speak in a video, heard by voice activity alone (no speech to text): for
//! checking that fetched subtitles' timing fits a video that has no plain subtitles of its own.

use std::path::Path;
use std::process::Stdio;

use burn::tensor::Device;
use helicon_models::VoiceActivity;
use tokio::io::AsyncReadExt;

use super::super::catalogue::VOICE_ACTIVITY;
use super::super::files::read_checked;
use super::{CHUNK, RATE, spans};

/// Samples read at a time: a whole number of chunks, about half a minute.
const BLOCK: usize = CHUNK * 1000;

/// The stretches of `video`'s audio track `audio` where people speak, (start, end) in seconds,
/// in order: its audio decoded with `ffmpeg` and heard by the voice activity model from
/// `folder`.
///
/// # Errors
///
/// When the model's file isn't there as the catalogue lists it, or the audio can't be decoded.
pub async fn speech(
    folder: &Path,
    ffmpeg: &Path,
    video: &Path,
    audio: i64,
) -> anyhow::Result<Vec<(f64, f64)>> {
    let folder = folder.to_path_buf();
    let model = tokio::task::spawn_blocking(move || {
        let file = VOICE_ACTIVITY
            .files
            .first()
            .ok_or_else(|| anyhow::anyhow!("the catalogue lists no voice activity file"))?;
        let bytes = read_checked(&folder, file)
            .map_err(|state| anyhow::anyhow!("the voice activity model is {state:?}"))?;
        let device = Device::flex();
        let model = VoiceActivity::load(bytes, &device)?;
        anyhow::Ok((model, device))
    })
    .await??;
    let model = std::sync::Arc::new(model);
    let mut input = std::ffi::OsString::from("file:");
    input.push(video);
    let mut child = tokio::process::Command::new(ffmpeg)
        .args(["-nostdin", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(input)
        .args([
            "-map",
            &format!("0:{audio}"),
            "-vn",
            "-sn",
            "-dn",
            "-ac",
            "1",
        ])
        .args(["-ar", &RATE.to_string(), "-f", "s16le", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| anyhow::anyhow!("ffmpeg's output couldn't be read"))?;
    let (mut probabilities, mut samples) = (Vec::new(), 0_usize);
    let mut bytes = vec![0_u8; BLOCK * 2];
    loop {
        let mut filled = 0;
        while filled < bytes.len() {
            match stdout.read(&mut bytes[filled..]).await? {
                0 => break,
                n => filled += n,
            }
        }
        let block: Vec<f32> = bytes[..filled]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| f32::from(i16::from_le_bytes(*pair)) / 32768.0)
            .collect();
        samples += block.len();
        let model = model.clone();
        let heard =
            tokio::task::spawn_blocking(move || model.0.probabilities(&block, &model.1)).await??;
        probabilities.extend(heard);
        if filled < bytes.len() {
            break;
        }
    }
    anyhow::ensure!(
        child.wait().await?.success(),
        "ffmpeg couldn't decode the audio"
    );
    #[allow(clippy::cast_precision_loss, reason = "sample counts of a recording")]
    let seconds = |s: usize| s as f64 / RATE as f64;
    Ok(spans(&probabilities, samples)
        .into_iter()
        .map(|s| (seconds(s.start), seconds(s.end)))
        .collect())
}
