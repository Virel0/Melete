use std::path::Path;

use super::*;
use crate::books::epub::testing::epub;

fn file(rel_path: &str) -> FoundFile {
    FoundFile {
        rel_path: rel_path.into(),
        size: 10,
        modified: 5,
    }
}

#[test]
fn files_and_folders_become_audiobooks() {
    let found = editions(
        [
            "Loose.mp3",
            "Author/One/One.m4b",
            "Author/Series/Book 1.m4b",
            "Author/Series/Other Book.m4b",
            "Author/Long/Long - Part 2.m4b",
            "Author/Long/Long - Part 1.m4b",
            "Author/Parts/10.mp3",
            "Author/Parts/2.mp3",
            "Author/Discs/CD 2/01.flac",
            "Author/Discs/CD 1/02.flac",
            "Author/Discs/CD 1/01.flac",
            "Author/Discs/cover.jpg",
        ]
        .into_iter()
        .map(file)
        .collect(),
    );
    let summary: Vec<(&str, Format, Vec<&str>)> = found
        .iter()
        .map(|f| {
            let parts = f.parts.iter().map(|(n, _)| n.as_str()).collect();
            (f.rel_path.as_str(), f.format, parts)
        })
        .collect();
    assert_eq!(
        summary,
        [
            (
                "Author/Discs",
                Format::Audio,
                vec!["CD 1/01.flac", "CD 1/02.flac", "CD 2/01.flac"]
            ),
            (
                "Author/Long",
                Format::Audio,
                vec!["Long - Part 1.m4b", "Long - Part 2.m4b"]
            ),
            ("Author/One/One.m4b", Format::M4b, vec![]),
            ("Author/Parts", Format::Audio, vec!["2.mp3", "10.mp3"]),
            ("Author/Series/Book 1.m4b", Format::M4b, vec![]),
            ("Author/Series/Other Book.m4b", Format::M4b, vec![]),
            ("Loose.mp3", Format::Mp3, vec![]),
        ]
    );
    let discs = &found[0];
    assert_eq!((discs.size, discs.modified), (30, 5));
}

#[test]
fn tags_name_the_book_and_its_people() {
    let tags: Tags = [
        ("album", "Dune (Unabridged)"),
        ("title", "Chapter 1"),
        ("artist", "Frank Herbert"),
        ("composer", "Simon Vance; Scott Brick"),
        ("genre", "Science Fiction"),
        ("date", "2006"),
        ("isbn", "978-0-441-17271-9"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    let read = from_tags(&tags, false);
    assert_eq!(read.title, "Dune");
    assert_eq!(
        read.credits,
        [
            (Role::Author, "Frank Herbert".to_owned()),
            (Role::Narrator, "Simon Vance".to_owned()),
            (Role::Narrator, "Scott Brick".to_owned()),
        ]
    );
    assert_eq!(read.subjects, ["Science Fiction"]);
    assert_eq!(read.published.as_deref(), Some("2006"));
    assert_eq!(read.isbn.as_deref(), Some("9780441172719"));
    // A part's own title isn't the book's.
    let tags: Tags = [("title".to_owned(), "Chapter 1".to_owned())].into();
    assert_eq!(from_tags(&tags, false).title, "");
    assert_eq!(from_tags(&tags, true).title, "Chapter 1");
}

/// Makes `path` (its format from its extension), `seconds` long, with ffmpeg's metadata file
/// `meta` (tags and chapters).
pub(crate) fn audio(path: &Path, seconds: u32, meta: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let meta_file = path.with_extension("meta.txt");
    std::fs::write(&meta_file, format!(";FFMETADATA1\n{meta}")).unwrap();
    let status = std::process::Command::new("ffmpeg")
        .args(["-loglevel", "error", "-y", "-f", "lavfi", "-i"])
        .arg(format!("sine=d={seconds}"))
        .arg("-i")
        .arg(&meta_file)
        .args(["-map", "0:a", "-map_metadata", "1", "-map_chapters", "1"])
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success());
    std::fs::remove_file(meta_file).unwrap();
}

pub(crate) const DUNE_M4B: &str = "album=Dune (Unabridged)\nartist=Frank Herbert\n\
    composer=Simon Vance\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=1000\ntitle=Book One\n\
    [CHAPTER]\nTIMEBASE=1/1000\nSTART=1000\nEND=3000\ntitle=Book Two\n";

#[tokio::test]
async fn scans_audiobooks_and_joins_them_to_their_ebooks() {
    let books = tempfile::tempdir().unwrap();
    let listen = tempfile::tempdir().unwrap();
    epub(
        &books.path().join("Frank Herbert/Dune/Dune.epub"),
        "<dc:title>Dune</dc:title><dc:creator>Frank Herbert</dc:creator>",
        &[],
    );
    audio(
        &listen.path().join("Frank Herbert/Dune/Dune.m4b"),
        3,
        DUNE_M4B,
    );
    // Parts in disc folders, named by their folders: no chapters of their own.
    let part = "album=Persuasion\nartist=Jane Austen\n";
    audio(
        &listen.path().join("Jane Austen/Persuasion/CD 1/01.flac"),
        1,
        part,
    );
    audio(
        &listen.path().join("Jane Austen/Persuasion/CD 2/01.flac"),
        2,
        part,
    );
    std::fs::write(listen.path().join("Broken.mp3"), b"not audio").unwrap();

    let pool = crate::db::open_in_memory().await;
    let configs = [
        ("books", LibraryKind::Books, books.path()),
        ("listen", LibraryKind::Audiobooks, listen.path()),
    ]
    .map(|(name, kind, path)| super::super::super::LibraryConfig {
        name: name.into(),
        kind,
        path: path.to_path_buf(),
    });
    let libraries = super::super::super::sync_config(&pool, &configs)
        .await
        .unwrap();
    super::super::scan(&pool, &libraries[0]).await.unwrap();
    let report = super::super::scan(&pool, &libraries[1]).await.unwrap();
    assert_eq!((report.files, report.added, report.unparsed), (3, 3, 1));

    type Row = (String, String, String, Option<f64>, i64, Option<String>);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT rel_path, format, title, duration_seconds, work_id, read_error FROM book_editions
         ORDER BY library_id, rel_path",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let (ebook, dune, persuasion, broken) = (&rows[0], &rows[2], &rows[3], &rows[1]);
    assert_eq!(dune.0, "Frank Herbert/Dune/Dune.m4b");
    assert_eq!((dune.1.as_str(), dune.2.as_str()), ("m4b", "Dune"));
    assert!((dune.3.unwrap() - 3.0).abs() < 0.2, "{:?}", dune.3);
    assert_eq!(dune.4, ebook.4, "one work with the EPUB");
    assert_eq!(
        (persuasion.0.as_str(), persuasion.1.as_str()),
        ("Jane Austen/Persuasion", "audio")
    );
    assert_eq!(persuasion.2, "Persuasion");
    assert!(broken.5.is_some(), "{broken:?}");

    let chapters: Vec<(Option<String>, i64, f64)> = sqlx::query_as(
        "SELECT c.title, c.part, c.start_seconds FROM book_audio_chapters c
         JOIN book_editions e ON e.id = c.edition_id ORDER BY e.rel_path, c.number",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let titles: Vec<(Option<&str>, i64)> = chapters
        .iter()
        .map(|(t, part, _)| (t.as_deref(), *part))
        .collect();
    assert_eq!(
        titles,
        [
            (Some("Book One"), 0),
            (Some("Book Two"), 0),
            (Some("01"), 0),
            (Some("01"), 1),
        ]
    );
    assert!((chapters[1].2 - 1.0).abs() < 0.01);
    let people: Vec<(String, String)> = sqlx::query_as(
        "SELECT c.role, p.name FROM book_credits c JOIN book_people p ON p.id = c.person_id
         JOIN book_editions e ON e.id = c.edition_id
         WHERE e.format = 'm4b' ORDER BY c.role",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        people,
        [
            ("author".to_owned(), "Frank Herbert".to_owned()),
            ("narrator".to_owned(), "Simon Vance".to_owned())
        ]
    );

    // Nothing changed: nothing is read again.
    let again = super::super::scan(&pool, &libraries[1]).await.unwrap();
    assert_eq!((again.files, again.added), (3, 0));
}

#[test]
fn long_tags_are_cut_to_an_ebooks_limits() {
    let many = |name: &str, n: usize| -> String {
        (0..n)
            .map(|i| format!("{name} {i}"))
            .collect::<Vec<_>>()
            .join(";")
    };
    let tags: Tags = [
        ("album", "é".repeat(5_000)),
        ("artist", many("Author", 1_000)),
        ("narrator", format!("{};Second", "N".repeat(5_000))),
        ("genre", many("Genre", 100_000)),
        ("comment", "𝄞".repeat(5_000_000 / 4)),
        ("language", "x".repeat(5_000)),
        ("publisher", "p".repeat(5_000)),
        ("date", "2006-01-02T00:00:00Z".to_owned()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    let read = from_tags(&tags, true);
    assert_eq!(read.title, "é".repeat(500));
    let authors = read.credits.iter().filter(|(r, _)| *r == Role::Author);
    assert_eq!(authors.count(), 50);
    assert_eq!(read.credits[50], (Role::Narrator, "N".repeat(500)));
    assert_eq!(read.credits[51], (Role::Narrator, "Second".to_owned()));
    assert_eq!(read.subjects.len(), 50);
    assert_eq!(read.subjects[49], "Genre 49");
    assert_eq!(read.description, Some("𝄞".repeat(10_000)));
    assert_eq!(read.language, Some("x".repeat(500)));
    assert_eq!(read.publisher, Some("p".repeat(500)));
    assert_eq!(read.published.as_deref(), Some("2006-01-02"));
}

#[tokio::test]
async fn long_chapter_and_part_titles_are_cut() {
    let dir = tempfile::tempdir().unwrap();
    let long = "Chapter ".repeat(100);
    audio(
        &dir.path().join("Book.m4b"),
        2,
        &format!("album=Book\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=2000\ntitle={long}\n"),
    );
    audio(
        &dir.path().join("Parts/01.flac"),
        1,
        &format!("album=Parts\ntitle={long}\n"),
    );
    let ffprobe = Path::new("ffprobe");
    let found = |rel_path: &str, parts: &[&str]| Found {
        rel_path: rel_path.into(),
        format: Format::Audio,
        size: 1,
        modified: 1,
        parts: parts.iter().map(|p| ((*p).to_owned(), 1)).collect(),
    };
    let cut = long.chars().take(120).collect::<String>().trim().to_owned();
    for found in [found("Book.m4b", &[]), found("Parts", &["01.flac"])] {
        let read = read_one(ffprobe, dir.path(), &found)
            .await
            .unwrap()
            .unwrap();
        let chapters = read.audio.unwrap().chapters;
        assert_eq!(chapters.len(), 1, "{}", found.rel_path);
        assert_eq!(chapters[0].title.as_ref(), Some(&cut), "{}", found.rel_path);
    }
}

/// An audiobook's folders never name the series of a work it shares with an ebook: that ebook
/// may be in a library someone can't see, or its series may be the true one.
#[tokio::test]
async fn an_audiobooks_folders_never_name_its_works_series() {
    let books = tempfile::tempdir().unwrap();
    let listen = tempfile::tempdir().unwrap();
    epub(
        &books.path().join("Frank Herbert/Dune.epub"),
        "<dc:title>Dune</dc:title><dc:creator>Frank Herbert</dc:creator>\
         <meta name=\"calibre:series\" content=\"Dune Saga\"/>\
         <meta name=\"calibre:series_index\" content=\"1\"/>",
        &[],
    );
    epub(
        &books.path().join("Jane Austen/Emma.epub"),
        "<dc:title>Emma</dc:title><dc:creator>Jane Austen</dc:creator>",
        &[],
    );
    audio(
        &listen
            .path()
            .join("Frank Herbert/Hidden Shelf/03 Dune/Dune.m4b"),
        1,
        "album=Dune\nartist=Frank Herbert\n",
    );
    audio(
        &listen
            .path()
            .join("Jane Austen/Hidden Shelf/07 Emma/Emma.m4b"),
        1,
        "album=Emma\nartist=Jane Austen\n",
    );

    let pool = crate::db::open_in_memory().await;
    let configs = [
        ("books", LibraryKind::Books, books.path()),
        ("listen", LibraryKind::Audiobooks, listen.path()),
    ]
    .map(|(name, kind, path)| super::super::super::LibraryConfig {
        name: name.into(),
        kind,
        path: path.to_path_buf(),
    });
    let libraries = super::super::super::sync_config(&pool, &configs)
        .await
        .unwrap();
    // Either order: the ebooks first, then the audiobooks; then a rescan of both.
    for library in [&libraries[0], &libraries[1], &libraries[0], &libraries[1]] {
        super::super::scan(&pool, library).await.unwrap();
    }
    let works: Vec<(String, i64, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT w.title, (SELECT count(*) FROM book_editions e WHERE e.work_id = w.id),
             s.name, w.series_number
         FROM book_works w LEFT JOIN book_series s ON s.id = w.series_id ORDER BY w.title",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        works,
        [
            (
                "Dune".to_owned(),
                2,
                Some("Dune Saga".to_owned()),
                Some("1".to_owned())
            ),
            ("Emma".to_owned(), 2, None, None),
        ]
    );
    let series: Vec<String> = sqlx::query_scalar("SELECT name FROM book_series")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(series, ["Dune Saga"]);

    // An audiobook on its own has no series from its folders either.
    let alone = tempfile::tempdir().unwrap();
    audio(
        &alone.path().join("Ann Author/Shelf/02 Alone/Alone.m4b"),
        1,
        "album=Alone\nartist=Ann Author\n",
    );
    let found = editions(vec![FoundFile {
        rel_path: "Ann Author/Shelf/02 Alone/Alone.m4b".into(),
        size: 1,
        modified: 1,
    }]);
    let mut read = read_one(Path::new("ffprobe"), alone.path(), &found[0])
        .await
        .unwrap()
        .unwrap();
    named_from_path(&mut read, LibraryKind::Audiobooks, &found[0]);
    assert_eq!((read.series, read.title.as_str()), (None, "Alone"));
}
