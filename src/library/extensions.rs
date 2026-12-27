//! The files a library adopts, told by their extensions.

use std::path::Path;

const VIDEO_EXTENSIONS: &[&str] = &[
    "mkv", "mp4", "m4v", "avi", "ts", "m2ts", "mov", "wmv", "webm", "mpg", "mpeg",
];

/// Music files a music library adopts (audiobooks, .m4b, are left out).
pub(crate) const AUDIO_EXTENSIONS: &[&str] = &[
    "flac", "mp3", "m4a", "aac", "ogg", "oga", "opus", "wav", "aif", "aiff", "wv", "ape", "mpc",
];

/// Dolby and Matroska audio a music library adopts too: Dolby Atmos and multichannel
/// music comes as raw E-AC-3, AC-3 or TrueHD, or in Matroska. The tag reader can't open these;
/// ffprobe says what they are (`music_spatial`). Kept out of `AUDIO_EXTENSIONS`, which says what
/// downloads and searches count as tracks.
pub(super) const SPATIAL_EXTENSIONS: &[&str] = &["ec3", "eac3", "ac3", "thd", "mlp", "mka"];

pub(super) fn is_video(name: &str) -> bool {
    has_extension(name, VIDEO_EXTENSIONS)
}

pub(super) fn has_extension(name: &str, extensions: &[&str]) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| extensions.contains(&e.to_lowercase().as_str()))
}
