use super::*;
use crate::library::{LibraryConfig, LibraryKind, scan, sync_config};

struct Home {
    pool: SqlitePool,
    dir: tempfile::TempDir,
}

impl Home {
    /// Libraries of films, music and comics, those of the folders `films`, `music`, `comics` there
    /// are.
    async fn new(files: &[(&str, &[u8])]) -> Self {
        let home = Self {
            pool: crate::db::open_in_memory().await,
            dir: tempfile::tempdir().unwrap(),
        };
        for (rel, contents) in files {
            home.write(rel, contents);
        }
        home.scan().await;
        home
    }

    fn at(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn write(&self, rel: &str, contents: &[u8]) {
        std::fs::create_dir_all(self.at(rel).parent().unwrap()).unwrap();
        std::fs::write(self.at(rel), contents).unwrap();
    }

    async fn scan(&self) {
        let configs: Vec<_> = [
            ("films", LibraryKind::Movies),
            ("music", LibraryKind::Music),
            ("comics", LibraryKind::Comics),
        ]
        .into_iter()
        .filter(|(name, _)| self.at(name).exists())
        .map(|(name, kind)| LibraryConfig {
            name: name.into(),
            kind,
            path: self.at(name),
        })
        .collect();
        for library in sync_config(&self.pool, &configs).await.unwrap() {
            scan(&self.pool, &library).await.unwrap();
        }
        crate::probe::probe_pending(&self.pool, Path::new("ffprobe"))
            .await
            .unwrap();
    }

    async fn run(&self) -> Option<Report> {
        run(&self.pool, Path::new("ffmpeg")).await.unwrap()
    }

    /// The report's damaged files: each one's file name, and why.
    async fn damaged(&self) -> Vec<String> {
        let found = odd::list(&self.pool, false).await.unwrap();
        let damaged = found.into_iter().filter(|f| f.kind == Kind::Damaged);
        damaged.map(|f| f.why).collect()
    }
}

/// A made-up clip or track of 20 seconds, big enough to damage; `args` choose what it's in.
fn made(name: &str, args: &[&str]) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(name);
    let video = "testsrc2=s=320x240:r=24:d=20,noise=alls=40:allf=t";
    let status = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-f", "lavfi", "-i", video])
        .args(["-f", "lavfi", "-i", "anoisesrc=d=20:a=0.3"])
        .args(args)
        .arg(&file)
        .status()
        .unwrap();
    assert!(status.success());
    std::fs::read(file).unwrap()
}

const FILM: [&str; 8] = [
    "-c:v",
    "libx264",
    "-preset",
    "ultrafast",
    "-b:v",
    "3M",
    "-c:a",
    "ac3",
];

/// `whole` without its last third.
fn cut(whole: &[u8]) -> Vec<u8> {
    whole[..whole.len() * 2 / 3].to_vec()
}

/// `whole` with nothing but zeros in a tenth of it, from the middle on.
fn hollow(whole: &[u8]) -> Vec<u8> {
    let mut out = whole.to_vec();
    let half = out.len() / 2;
    out[half..half + whole.len() / 10].fill(0);
    out
}

fn book(broken: bool) -> Vec<u8> {
    use std::io::Write;
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let plain =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for page in 1..=3 {
        zip.start_file(format!("{page}.txt"), plain).unwrap();
        zip.write_all(&[page; 5000]).unwrap();
    }
    // A comic needs a page.
    zip.start_file("4.png", plain).unwrap();
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(4, 4)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    zip.write_all(png.get_ref()).unwrap();
    let mut out = zip.finish().unwrap().into_inner();
    if broken {
        out[2000] ^= 0xff;
    }
    out
}

#[tokio::test]
async fn damaged_films_are_told_from_sound_ones() {
    let mkv = made("a.mkv", &FILM);
    let mp4 = made("a.mp4", &[&FILM[..], &["-movflags", "+faststart"]].concat());
    let home = Home::new(&[
        ("films/Fine (2001)/Fine (2001).mkv", &mkv),
        ("films/Good (2002)/Good (2002).mp4", &mp4),
        ("films/Cut (2003)/Cut (2003).mkv", &cut(&mkv)),
        ("films/Short (2004)/Short (2004).mp4", &cut(&mp4)),
        ("films/Holed (2005)/Holed (2005).mkv", &hollow(&mkv)),
        ("films/Torn (2006)/Torn (2006).mp4", &hollow(&mp4)),
    ])
    .await;
    assert_eq!(home.run().await, None, "off until an admin starts it");
    start(&home.pool, false).await.unwrap();
    let report = home.run().await.unwrap();
    let expected = Report {
        read: 6,
        damaged: 4,
        passed: 0,
        finished: true,
    };
    assert_eq!(report, expected);
    let why = home.damaged().await;
    assert_eq!(why.len(), 4, "{why:?}");
    let cut_short = |why: &str, name: &str| {
        why.starts_with(&format!("{name} is cut short: it stops at 0:1"))
            && why.ends_with(" of 0:20")
    };
    assert!(cut_short(&why[0], "Cut (2003).mkv"), "{}", why[0]);
    let partway = "is damaged partway: it may skip or freeze there";
    assert_eq!(why[1], format!("Holed (2005).mkv {partway}"));
    assert!(cut_short(&why[2], "Short (2004).mp4"), "{}", why[2]);
    assert_eq!(why[3], format!("Torn (2006).mp4 {partway}"));

    // They stay in the report through the next scans, until they change.
    home.scan().await;
    odd::check_unreadable(&home.pool).await.unwrap();
    assert_eq!(home.damaged().await.len(), 4);
    home.write("films/Cut (2003)/Cut (2003).mkv", &mkv);
    home.scan().await;
    odd::check_unreadable(&home.pool).await.unwrap();
    assert_eq!(home.damaged().await.len(), 3);
    let now = status(&home.pool).await.unwrap();
    assert_eq!((now.files, now.read, now.damaged), (6, 5, 3));
}

#[tokio::test]
async fn damaged_music_and_books_are_told_from_sound_ones() {
    let flac = made("a.flac", &["-map", "1:a", "-c:a", "flac"]);
    let mp3 = made(
        "a.mp3",
        &["-map", "1:a", "-c:a", "libmp3lame", "-b:a", "320k"],
    );
    let home = Home::new(&[
        ("music/Someone/Songs/01 Fine.flac", &flac),
        ("music/Someone/Songs/02 Good.mp3", &mp3),
        ("music/Someone/Songs/03 Holed.flac", &hollow(&flac)),
        ("music/Someone/Songs/04 Short.mp3", &cut(&mp3)),
        ("comics/Fine.cbz", &book(false)),
        ("comics/Torn.cbz", &book(true)),
    ])
    .await;
    start(&home.pool, false).await.unwrap();
    let report = home.run().await.unwrap();
    assert_eq!((report.read, report.damaged, report.passed), (6, 3, 0));
    let why = home.damaged().await;
    assert_eq!(
        why[0],
        "Torn.cbz is damaged: part of what's in it can't be read"
    );
    assert_eq!(
        why[1],
        "03 Holed.flac is damaged partway: it may skip there"
    );
    assert!(
        why[2].starts_with("04 Short.mp3 is damaged or cut short: 0:1"),
        "{why:?}"
    );
}

#[tokio::test]
async fn it_waits_for_people_watching_carries_on_and_reads_again_when_asked() {
    let home = Home::new(&[
        ("comics/One.cbz", &book(false)),
        ("comics/Two.cbz", &book(false)),
    ])
    .await;
    let pool = &home.pool;
    let never = status(pool).await.unwrap();
    assert_eq!((never.running, never.files, never.read), (false, 2, 0));
    assert_eq!((never.started_at, never.finished_at), (None, None));

    // Someone's place was kept just now: nothing is read until it's a while ago.
    let user = crate::auth::create_user(
        pool,
        "alice",
        crate::auth::generate_password().unwrap(),
        false,
    )
    .await
    .unwrap()
    .unwrap();
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (90, 'other', 'movies', '/other');
         INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation)
             VALUES (1, 90, 'A (2000)', 'A', 1);
         INSERT INTO media_files (id, library_id, rel_path, size, modified_at, movie_id,
             first_seen_generation, seen_generation, missing_since)
             VALUES (1, 90, 'A (2000)/A.mkv', 1, 1, 1, 1, 1, 1)",
    )
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO playback_progress (user_id, file_id, position_seconds, updated_at)
         VALUES (?, 1, 60, ?)",
    )
    .bind(user.id)
    .bind(unix_now())
    .execute(pool)
    .await
    .unwrap();
    start(pool, false).await.unwrap();
    let waits = tokio::time::timeout(Duration::from_millis(500), home.run()).await;
    assert!(waits.is_err());
    let now = status(pool).await.unwrap();
    assert!(now.running && now.waiting && now.read == 0);

    // As after a restart: it's still on, and reads what's left.
    sqlx::query("UPDATE playback_progress SET updated_at = 1")
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(home.run().await.unwrap().read, 2);
    let done = status(pool).await.unwrap();
    assert!(!done.running && done.finished_at.is_some() && done.read == 2);

    // Only what's new, then everything.
    home.write("comics/Three.cbz", &book(true));
    home.scan().await;
    start(pool, false).await.unwrap();
    assert_eq!(home.run().await.unwrap().read, 1);
    start(pool, true).await.unwrap();
    assert_eq!(status(pool).await.unwrap().read, 0);
    assert_eq!(home.damaged().await.len(), 1, "known until it's read again");
    stop(pool).await.unwrap();
    assert_eq!(home.run().await, None);
    let stopped = status(pool).await.unwrap();
    assert!(!stopped.running && stopped.finished_at.is_none());
    start(pool, false).await.unwrap();
    assert_eq!(home.run().await.unwrap().read, 3);
}

#[tokio::test]
async fn a_file_changed_since_the_scan_is_passed_over() {
    let home = Home::new(&[("comics/One.cbz", &book(false))]).await;
    home.write("comics/One.cbz", b"something else");
    start(&home.pool, false).await.unwrap();
    let report = home.run().await.unwrap();
    assert_eq!((report.read, report.passed, report.finished), (0, 1, true));
    assert_eq!(status(&home.pool).await.unwrap().read, 0);
}
