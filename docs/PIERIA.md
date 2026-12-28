# Checking a Pieria build with Melete

Melete still needs FFmpeg and ffprobe. The standard and local AI release
images install Jellyfin FFmpeg. Neither selects the optional Cargo feature
`pieria` or installs a Pieria executable. The separate [CI job](../.github/workflows/ci.yml)
compiles the feature. Passing that job alone does not test a particular CLI.

## Before trying a helper

Build Melete with `cargo build --release --locked --features pieria`.
For a custom Docker build the corresponding build argument is
`MELETE_FEATURES=pieria`. Provide the trusted executable separately. Use an
absolute path inside the server's filesystem, executable by the server and
outside media folders or directories writable by download clients.

There are two components to check. [Cargo.toml](../Cargo.toml) pins the
Rust library that reads reports. The operator chooses the CLI that produces
them. Record both revisions and the CLI build options when testing a
release. An unchanged report schema or version string alone does not
establish that a helper understands a particular command or media format.

Keep `MELETE_FFMPEG` and `MELETE_FFPROBE` pointing to their respective tools.
In particular, [pending library scans](../src/probe/storing.rs) check
`ffprobe -version` before examining any files, even with native probes
enabled. [Intro and credit analysis](../src/segments/mod.rs) checks
`ffmpeg -version` before starting work.

## What to try

Start with a disposable library and generated media. Leave settings unset
until testing the matching row. Every entry in the first column below
takes an absolute path to the CLI. A single executable can serve several
roles. Restart the server after changing the environment.

| Setting | Where Melete tries Pieria | What stays with the existing tools |
|---|---|---|
| [MELETE_PIERIA_COMPARE](decisions/pieria-comparison.md) | Compare successful pending library probes | Store ffprobe's answer. This takes precedence over the library, import and audiobook trials. |
| [MELETE_PIERIA_KEYFRAMES](decisions/pieria-keyframe-comparison.md) | Compare video copy indexes | Use the reference index. Takes precedence over the copy index trial. |
| [MELETE_PIERIA_PROBE](decisions/pieria-library-probes.md) | Eligible library media and chapters, including [HEVC MP4](decisions/pieria-hevc-mp4-probe.md), [Matroska](decisions/pieria-matroska.md) and [lossless audio](decisions/pieria-lossless-audio.md) | Tagged music scans, ambiguous language tags and unsupported layouts still use ffprobe. |
| [MELETE_PIERIA_IMPORT](decisions/pieria-import-probes.md) | Positive matches for staged MP4 or M4V movies and episodes | ffprobe handles uncertain matches and negative decisions. |
| [MELETE_PIERIA_BOOKS](decisions/pieria-audiobooks.md) | Selected M4B, M4A and FLAC audiobook parts | Other formats and ambiguous chapters or tags need the reference reader. |
| [MELETE_PIERIA_COPY_INDEX](decisions/pieria-copy-index.md) | Eligible AVC or HEVC MP4 and M4V copy indexes on cache misses | Uncertain cut points and other containers use ffprobe. |
| [MELETE_PIERIA_SUBTITLES](decisions/pieria-library-subtitles.md) | Selected embedded SubRip, WebVTT and MP4 text tracks | Keep cached results. Other conversion, fonts and burn-in still need the existing paths. |
| [MELETE_PIERIA_REMUX](decisions/pieria-library-segments.md) | Eligible library HLS video copy plans, including [M2TS windows](decisions/pieria-m2ts-window.md) and selected [audio mixes](decisions/pieria-stereo-mix.md) | General transcoding, filters and burn-in need FFmpeg. A native-only request can fail if the plan is unsupported. |
| [MELETE_PIERIA_PREVIEW](decisions/preview-conversion.md) | Explicit H.264 conversion of eligible download previews | Direct playback is independent. Unsupported conversion does not automatically hand a private source to FFmpeg. |

For preview conversion, `MELETE_PIERIA_PREVIEW_HEIGHT` accepts 360 (default),
720 or 1080. [Batched reads](decisions/preview-batch.md) require
`MELETE_PIERIA_PREVIEW_BATCH=1` and an eligible completed download.
[VA-API](decisions/preview-vaapi.md) requires `MELETE_PIERIA_PREVIEW_API=vaapi`.
Keep CPU and ordinary reads as controls. Test a seek into a different
segment and revoke access while a read is in progress.

## Check and roll back

With a trusted absolute CLI path in the shell variable `PIERIA`, FFmpeg
and ffprobe on PATH, and the test dependencies in [CONTRIBUTING.md](../CONTRIBUTING.md),
run these from a clean checkout with the comparison settings unset.

```sh
MELETE_TEST_PIERIA="$PIERIA" MELETE_PIERIA_IMPORT="$PIERIA" \
  cargo test --locked --features pieria --bin melete -- \
  probe::pieria:: transfer::verify::inspection:: --include-ignored --test-threads=1

MELETE_PIERIA_PREVIEW="$PIERIA" MELETE_PIERIA_PREVIEW_HEIGHT=1080 \
  cargo test --locked --features pieria --bin melete -- \
  convert_private_remote_segments --ignored --test-threads=1
```

The second group uses local services and generated videos. Check that the
test runner selected tests. Repeat without the helper settings for ordinary
tests, including `api::downloads::streaming::`. Compare a known supported
and an unsupported case. A successful HTTP response alone may be fallback.

[Local counters](decisions/pieria-totals.md) report cumulative values
every 100 decisions per kind. Use differences for the same kind within a
single server run. A playlist can produce many segments, so adding their
counts would misstate coverage. The [media source](decisions/pieria-media-source.md)
keeps authentication and paths with Melete. A trusted helper can still read
private metadata in the bytes it receives. Keep logs and fixtures local.

To roll back, unset the trial variables and restart. Already stored probes
and cached conversions can outlast a restart. Check fresh fixtures before
drawing conclusions. Do not delete an existing library to repeat a test.
