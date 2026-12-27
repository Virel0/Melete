//! What's inside a download is checked before any of it is put in place: what could be run is
//! held for an admin, and a subtitle or cover that isn't one is left out.

use super::verifying::{clip, fixes};
use super::*;

/// The start of a Windows program.
fn program() -> Vec<u8> {
    let mut bytes = vec![0u8; 512];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[0x3c] = 0x80;
    bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
    bytes
}

const TIMED: &[u8] = b"1\n00:00:01,000 --> 00:00:02,000\nHi\n";

impl Rig {
    async fn held_why(&self, id: i64) -> Option<String> {
        sqlx::query_scalar("SELECT held FROM downloads WHERE id = ?")
            .bind(id)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    /// A finished download of the wanted movie holding `files`, brought home.
    async fn film(&self, files: &[(&str, Vec<u8>)]) -> i64 {
        let wanted = self.want_movie(None).await;
        let files = self.seed(files);
        let id = self
            .movie_download(wanted, "Some.Movie.2024.1080p.WEB-DL", &files)
            .await;
        self.bring(id).await;
        id
    }

    async fn bring(&self, id: i64) {
        let again = transfer(&self.pool, &self.seedbox, Some(&fixes()), id)
            .await
            .unwrap();
        assert_eq!(again, None, "nothing is searched for");
    }

    /// Hands a held download back, as an admin's "Import anyway" does.
    async fn let_in(&self, id: i64) {
        sqlx::query("UPDATE downloads SET held = NULL, import_anyway = 1 WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_film_that_comes_with_a_shortcut_is_held_until_an_admin_lets_it_in() {
    let r = rig().await;
    let id = r
        .film(&[
            ("Some.Movie.2024/Some.Movie.2024.mkv", clip(120)),
            (
                "Some.Movie.2024/CD.lnk",
                b"\x4c\0\0\0\x01\x14\x02\0".to_vec(),
            ),
            ("Some.Movie.2024/Some.Movie.2024.nfo", b"nfo".to_vec()),
        ])
        .await;
    let why = "it holds a shortcut, CD.lnk, which a film, music or a book never needs";
    assert_eq!(r.held_why(id).await.as_deref(), Some(why));
    let (state, message, destination, _) = r.state(id).await;
    assert_eq!(
        (state.as_str(), message.unwrap()),
        (
            "completed",
            format!("held for an admin: {why}; choose Import anyway or Block it")
        )
    );
    assert_eq!(destination, None);
    assert!(r.movies().is_empty(), "{:?}", r.movies());
    assert!(r.blocklisted().await.is_empty(), "an admin's to say");

    r.let_in(id).await;
    r.bring(id).await;
    let (state, message, ..) = r.state(id).await;
    assert_eq!(state, "imported", "{message:?}");
    assert_eq!(r.movies(), ["Some Movie (2024)/Some.Movie.2024.mkv"]);
}

#[tokio::test]
async fn a_program_named_as_a_film_is_held_and_leaves_nothing_behind() {
    let r = rig().await;
    let id = r
        .film(&[
            ("Some.Movie.2024/Some.Movie.2024.mkv", program()),
            ("Some.Movie.2024/Some.Movie.2024.en.srt", TIMED.to_vec()),
        ])
        .await;
    assert_eq!(
        r.held_why(id).await.as_deref(),
        Some("Some.Movie.2024.mkv is a program, not a video")
    );
    assert!(r.movies().is_empty(), "{:?}", r.movies());
    assert!(!r.local.path().join("movies/Some Movie (2024)").exists());
    assert_eq!(next_due(&r.pool).await.unwrap(), None, "it waits");

    // Let in, it's still no film: how long it runs can't be read.
    r.let_in(id).await;
    transfer(&r.pool, &r.seedbox, Some(&fixes()), id)
        .await
        .unwrap();
    assert_eq!(r.state(id).await.0, "failed");
    assert!(r.movies().is_empty(), "{:?}", r.movies());
}

#[tokio::test]
async fn subtitles_that_arent_are_left_out_and_the_film_comes_home() {
    let r = rig().await;
    let id = r
        .film(&[
            ("Some.Movie.2024/Some.Movie.2024.mkv", clip(120)),
            ("Some.Movie.2024/Some.Movie.2024.en.srt", TIMED.to_vec()),
            (
                "Some.Movie.2024/Some.Movie.2024.fr.srt",
                b"<html><p>Not found</p></html>".to_vec(),
            ),
        ])
        .await;
    let (state, message, ..) = r.state(id).await;
    assert_eq!(state, "imported", "{message:?}");
    assert_eq!(
        message.as_deref(),
        Some("in the library; left out: Some.Movie.2024.fr.srt is a web page, not subtitles")
    );
    assert_eq!(
        r.movies(),
        [
            "Some Movie (2024)/Some.Movie.2024.en.srt",
            "Some Movie (2024)/Some.Movie.2024.mkv"
        ],
        "and no part file"
    );

    // An archive named as subtitles is no slip: the whole download is held.
    let r = rig().await;
    let id = r
        .film(&[
            ("Some.Movie.2024/Some.Movie.2024.mkv", clip(120)),
            (
                "Some.Movie.2024/Some.Movie.2024.en.srt",
                b"PK\x03\x04".to_vec(),
            ),
        ])
        .await;
    assert_eq!(
        r.held_why(id).await.as_deref(),
        Some("Some.Movie.2024.en.srt is an archive, not subtitles")
    );
    assert!(r.movies().is_empty(), "{:?}", r.movies());
}

#[tokio::test]
async fn letting_a_film_in_still_compares_its_running_time() {
    let r = rig().await;
    let wanted = r.want_movie(None).await;
    r.runtime(wanted, 170).await;
    let files = r.seed(&[
        ("Some.Movie.2024/Some.Movie.2024.mkv", clip(92 * 60)),
        ("Some.Movie.2024/play.bat", b"@echo off".to_vec()),
    ]);
    let id = r
        .movie_download(wanted, "Some.Movie.2024.1080p.WEB-DL", &files)
        .await;
    r.bring(id).await;
    assert!(r.held_why(id).await.is_some());
    r.let_in(id).await;
    transfer(&r.pool, &r.seedbox, Some(&fixes()), id)
        .await
        .unwrap();
    let (state, message, ..) = r.state(id).await;
    assert_eq!(state, "failed");
    assert!(message.unwrap().contains("the film runs 2 h 50 m"));
    assert!(r.movies().is_empty(), "{:?}", r.movies());
}

#[tokio::test]
async fn a_cover_that_isnt_a_picture_is_left_out_of_an_album() {
    let r = rig().await;
    let files = r.seed(&[
        ("OK Computer/01 - Airbag.flac", data(1_000, 7)),
        ("OK Computer/cover.jpg", b"<!doctype html>".to_vec()),
    ]);
    let id = r.album_download(Some("1997-05-21"), &files).await;
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    let (state, message, destination, _) = r.state(id).await;
    assert_eq!(state, "imported", "{message:?}");
    assert_eq!(
        message.as_deref(),
        Some("in the library; left out: cover.jpg is a web page, not a picture")
    );
    assert_eq!(tree(Path::new(&destination.unwrap())), ["01 - Airbag.flac"]);
}

#[tokio::test]
async fn a_video_is_opened_though_tmdb_has_no_runtime() {
    // Sound alone, in a video's container.
    let dir = tempfile::tempdir().unwrap();
    let sound = dir.path().join("sound.mkv");
    let status = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg("anullsrc=r=8000:cl=mono")
        .args(["-t", "5", "-c:a", "flac"])
        .arg(&sound)
        .status()
        .expect("ffmpeg is installed");
    assert!(status.success());
    for (contents, said) in [
        (
            std::fs::read(&sound).unwrap(),
            "has no picture, so it isn't a video",
        ),
        (data(300_000, 4), "couldn't read how long"),
    ] {
        let r = rig().await;
        let wanted = r.want_movie(None).await;
        let files = r.seed(&[("Some.Movie.2024/Some.Movie.2024.mkv", contents)]);
        let id = r
            .movie_download(wanted, "Some.Movie.2024.1080p.WEB-DL", &files)
            .await;
        let again = transfer(&r.pool, &r.seedbox, Some(&fixes()), id)
            .await
            .unwrap();
        assert_eq!(again, Some(Target::Movie(wanted)), "another is looked for");
        let (state, message, ..) = r.state(id).await;
        let message = message.unwrap();
        assert_eq!(state, "failed", "{message}");
        assert!(message.contains(said), "{message}");
        assert!(r.movies().is_empty(), "{:?}", r.movies());
    }
    let r = rig().await;
    let id = r
        .film(&[("Some.Movie.2024/Some.Movie.2024.mkv", clip(120))])
        .await;
    assert_eq!(r.state(id).await.0, "imported");
}

#[tokio::test]
async fn a_video_that_cant_be_read_comes_in_once_an_admin_says_its_right() {
    let r = rig().await;
    let wanted = r.want_movie(None).await;
    crate::runtime_checks::say_right(&r.pool, crate::search::Title::Movie(wanted))
        .await
        .unwrap()
        .unwrap();
    let files = r.seed(&[("Some.Movie.2024/Some.Movie.2024.mkv", data(300_000, 4))]);
    let id = r
        .movie_download(wanted, "Some.Movie.2024.1080p.WEB-DL", &files)
        .await;
    r.bring(id).await;
    let (state, message, ..) = r.state(id).await;
    assert_eq!(state, "imported", "{message:?}");
}
