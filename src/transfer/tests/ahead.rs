//! A download's videos are looked inside on the download server, before anything is copied.

use std::io::Write as _;

use super::verifying::{clip, fixes};
use super::*;
use crate::transfer::ahead::{inside, look};

/// Runs ffmpeg in `dir` with `args`, and reads what it wrote to `name`.
fn made(dir: &Path, args: &[&str], name: &str) -> Vec<u8> {
    let status = std::process::Command::new("ffmpeg")
        .current_dir(dir)
        .args(["-v", "error", "-y"])
        .args(args)
        .arg(name)
        .status()
        .expect("ffmpeg is installed");
    assert!(status.success(), "{args:?}");
    std::fs::read(dir.join(name)).unwrap()
}

/// Makes a Matroska file `size` bytes long with an element that holds nothing (EBML's Void):
/// the same video in a longer file, which takes no more of the disk.
fn lengthen(file: &Path, size: u64) {
    let mut open = std::fs::OpenOptions::new().append(true).open(file).unwrap();
    let left = size - open.metadata().unwrap().len() - 9;
    open.write_all(&[0xec]).unwrap();
    open.write_all(&(left | 1 << 56).to_be_bytes()).unwrap();
    open.set_len(size).unwrap();
}

impl Rig {
    /// A download server's `name` of 80 MiB running `seconds`, as Deluge lists it.
    fn long(&self, name: &str, seconds: u32) -> String {
        const SIZE: u64 = 80 * 1024 * 1024;
        let mut files: Vec<serde_json::Value> =
            serde_json::from_str(&self.seed(&[(name, clip(seconds))])).unwrap();
        lengthen(&self.remote.path().join("Completed").join(name), SIZE);
        files[0]["size"] = SIZE.into();
        serde_json::to_string(&files).unwrap()
    }

    /// The bytes counted as copied home, the parts recorded and the folders made.
    async fn copied(&self, id: i64) -> (Option<i64>, String, String) {
        sqlx::query_as("SELECT copied, partials, created_dirs FROM downloads WHERE id = ?")
            .bind(id)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn another_film_is_found_out_before_anything_is_copied() {
    let r = rig().await;
    let wanted = r.want_movie(None).await;
    r.runtime(wanted, 170).await;
    let files = r.long("Some.Movie.2024.mkv", 92 * 60);
    let id = r
        .movie_download(wanted, "Some.Movie.2024.1080p.WEB-DL", &files)
        .await;
    transfer(&r.pool, &r.seedbox, Some(&fixes()), id)
        .await
        .unwrap();
    let (state, message, ..) = r.state(id).await;
    let message = message.unwrap();
    assert_eq!(state, "failed", "{message}");
    assert!(
        message.contains("Some.Movie.2024.mkv runs 1 h 32 m; the film runs 2 h 50 m"),
        "{message}"
    );
    assert_eq!(
        r.copied(id).await,
        (None, "[]".into(), "[]".into()),
        "no copy was begun"
    );
    // It counts toward the film's runtime being wrong, as one found out after copying does.
    let measured: Vec<f64> = sqlx::query_scalar("SELECT last_seconds FROM runtime_checks")
        .fetch_all(&r.pool)
        .await
        .unwrap();
    assert_eq!(measured, [5520.0]);
}

#[tokio::test]
async fn one_the_profile_cant_use_is_found_out_before_anything_is_copied() {
    let r = rig().await;
    let wanted = r.want_movie(None).await;
    let files = r.long("Some.Movie.2024.mkv", 120);
    let id = r
        .movie_download(wanted, "Some.Movie.2024.1080p.WEB-DL", &files)
        .await;
    let row = sqlx::query_as(
        "SELECT title, wanted_movie_id, wanted_series_id, season, episode,
             wanted_album_id, save_path, files, attempts, episodes FROM downloads WHERE id = ?",
    )
    .bind(id)
    .fetch_one(&r.pool)
    .await
    .unwrap();
    let plan = plan(&r.pool, &r.seedbox, &row).await.unwrap().unwrap();
    let check = |language: &str| verify::Check {
        expected: None,
        needs: crate::languages::Language::parse(language),
        ffprobe: Some("ffprobe".into()),
        measured: std::sync::Mutex::new(None),
    };
    let connection = r.seedbox.connect().await.unwrap();
    let stop = look(&r.pool, &connection, id, &plan, &check("en")).await;
    let Err(Stop::Unsuitable(why)) = stop else {
        panic!("{stop:?}");
    };
    assert!(
        why.contains("the profile needs en audio or subtitles"),
        "{why}"
    );
    // What an earlier try began to copy was looked at then.
    copy::record_partial(&r.pool, id, Path::new("/media/movies/.part"))
        .await
        .unwrap();
    let again = look(&r.pool, &connection, id, &plan, &check("en")).await;
    assert_eq!(again, Ok(()));
}

#[tokio::test]
async fn a_video_says_as_much_by_its_ends_as_whole() {
    let r = rig().await;
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    std::fs::write(
        at.join("words.srt"),
        "1\n00:00:01,000 --> 00:00:02,000\nHi\n",
    )
    .unwrap();
    // Noise doesn't compress, so ten seconds of it are more than is read of the start.
    let source = "nullsrc=size=640x360:rate=24:duration=10,geq=random(1)*255:128:128";
    let mut args = vec![
        "-f",
        "lavfi",
        "-i",
        source,
        "-f",
        "lavfi",
        "-i",
        "sine=d=10",
    ];
    args.extend(["-i", "words.srt", "-map", "0", "-map", "1", "-map", "2"]);
    args.extend(["-c:v", "libx264", "-preset", "ultrafast", "-qp", "8"]);
    args.extend(["-c:a", "aac", "-metadata:s:a:0", "language=jpn"]);
    args.extend(["-metadata:s:s:0", "language=eng"]);
    let whole = made(at, &args, "a.mkv");
    assert!(whole.len() > 12 * 1024 * 1024, "{}", whole.len());
    // What an MP4 holds is written at its end; a TS says its length only by its last moment.
    let copy = ["-i", "a.mkv", "-c:v", "copy", "-c:a", "copy"];
    let mp4 = made(at, &[&copy[..], &["-c:s", "mov_text"]].concat(), "a.mp4");
    let ts = made(at, &copy, "a.ts");
    // Fonts before the picture, longer than the first look.
    std::fs::write(at.join("font.ttf"), vec![7; 20 * 1024 * 1024]).unwrap();
    let font = ["-attach", "font.ttf", "-metadata:s:t", "mimetype=font/ttf"];
    let mkv = ["-i", "a.mkv", "-map", "0", "-c", "copy"];
    let fonts = made(at, &[&mkv[..], &font[..]].concat(), "fonts.mkv");
    let connection = r.seedbox.connect().await.unwrap();
    for (name, video, size) in [
        ("a.mkv", whole, None),
        ("a.mp4", mp4, None),
        ("a.ts", ts, None),
        // Long enough for the second look to be worth it.
        ("fonts.mkv", fonts, Some(400 * 1024 * 1024)),
    ] {
        r.seed(&[(name, video)]);
        let remote = r.remote.path().join("Completed").join(name);
        if let Some(size) = size {
            lengthen(&remote, size);
        }
        let planned = Planned {
            remote: format!("/Completed/{name}"),
            size: std::fs::metadata(&remote).unwrap().len(),
            folder: String::new(),
            name: name.into(),
        };
        let ends = inside(&connection.sftp, Path::new("ffprobe"), &planned)
            .await
            .unwrap_or_else(|| panic!("{name} says nothing"));
        let whole = crate::probe::probe(Path::new("ffprobe"), &remote)
            .await
            .unwrap();
        let said = |info: &crate::probe::MediaInfo| {
            let audio: Vec<_> = info.audio.iter().map(|a| a.language.clone()).collect();
            let shown: Vec<_> = info.subtitles.iter().map(|s| s.language.clone()).collect();
            (info.duration_seconds, info.video.len(), audio, shown)
        };
        assert_eq!(said(&ends), said(&whole), "{name}");
    }
    // Not a video at all: nothing is said of it, so it's copied and checked as before.
    let junk = data(300_000, 6);
    r.seed(&[("junk.mkv", junk.clone())]);
    let planned = Planned {
        remote: "/Completed/junk.mkv".into(),
        size: junk.len() as u64,
        folder: String::new(),
        name: "junk.mkv".into(),
    };
    assert!(
        inside(&connection.sftp, Path::new("ffprobe"), &planned)
            .await
            .is_none()
    );
}
