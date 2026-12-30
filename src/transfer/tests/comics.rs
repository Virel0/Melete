//! Bringing comics home one volume at a time: each checked by its ComicInfo or its name, those
//! that fit placed, and the download held when one doesn't.

use super::*;

impl Rig {
    /// A comics library, Berserk wanted in colour in it, and a finished download of `files`
    /// whose name said `volumes`.
    async fn comic_download(&self, files: &str, volumes: &str) -> i64 {
        let comics = self.local.path().join("comics");
        std::fs::create_dir_all(&comics).unwrap();
        std::fs::write(comics.join(".keep"), b"").unwrap();
        sqlx::query(
            "INSERT INTO libraries (id, name, kind, path) VALUES (6, 'comics', 'comics', ?);
             INSERT INTO wanted_comics (id, title, key, manga, colour, language, library_id,
                 monitored, wants, follow_new, added_at)
                 VALUES (7, 'Berserk (Colored)', 'berserk colored', 1, 'colour', 'en', 6, 1,
                     'all', 1, 0);",
        )
        .bind(comics.to_string_lossy().into_owned())
        .execute(&self.pool)
        .await
        .unwrap();
        sqlx::query_scalar(
            "INSERT INTO downloads (infohash, title, wanted_comic_id, decision, state, save_path,
                 files, added_at, updated_at, completed_at)
             VALUES (lower(hex(randomblob(20))), 'Berserk (Colored) v01-v03', 7,
                 json_object('volumes', json(?)), 'completed', '/home/user/Completed', ?, 0, 0, 0)
             RETURNING id",
        )
        .bind(volumes)
        .bind(files)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }
}

/// A CBZ of one page whose ComicInfo says `info` (its inner XML).
fn cbz(info: &str) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v.cbz");
    let xml = format!("<?xml version=\"1.0\"?><ComicInfo>{info}</ComicInfo>");
    crate::books::archive::testing::zip(
        &path,
        &[
            ("001.png", b"not really a png"),
            ("ComicInfo.xml", xml.as_bytes()),
        ],
    );
    std::fs::read(path).unwrap()
}

#[tokio::test]
async fn each_volume_of_a_pack_is_checked_and_those_that_fit_come_home() {
    let r = rig().await;
    let one = cbz("<Series>Berserk</Series><Number>1</Number><BlackAndWhite>No</BlackAndWhite>");
    let three = cbz("<Series>Berserk</Series><Number>3</Number>");
    let files = r.seed(&[
        ("Berserk (Colored)/Berserk v01.cbz", one.clone()),
        (
            "Berserk (Colored)/Berserk v02.cbz",
            cbz("<Series>Berserk</Series><Number>2</Number><BlackAndWhite>Yes</BlackAndWhite>"),
        ),
        ("Berserk (Colored)/Berserk v03.cbz", three.clone()),
        ("Berserk (Colored)/Berserk v03.cbr", data(50, 1)),
    ]);
    let id = r.comic_download(&files, r#"["1","2","3"]"#).await;
    assert_eq!(next_due(&r.pool).await.unwrap(), Some(id));
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();

    let dir = r.local.path().join("comics/Berserk (Colored)");
    assert_eq!(
        tree(&dir),
        ["Volume 01.cbz", "Volume 03.cbz"],
        "the volumes that fit, by the best format; no part files"
    );
    assert_eq!(std::fs::read(dir.join("Volume 03.cbz")).unwrap(), three);
    let (state, message, ..) = r.state(id).await;
    assert_eq!(state, "completed");
    assert!(
        message
            .unwrap()
            .starts_with("held for an admin: Volume 02.cbz: it says it's in black and white"),
        "the volume that didn't fit is named, and why"
    );
    assert_eq!(next_due(&r.pool).await.unwrap(), None);

    // Import anyway: the held volume comes home unchecked; the others aren't copied again.
    sqlx::query("UPDATE downloads SET held = NULL, import_anyway = 1 WHERE id = ?")
        .bind(id)
        .execute(&r.pool)
        .await
        .unwrap();
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    let (state, message, destination, _) = r.state(id).await;
    assert_eq!(state, "imported", "{message:?}");
    assert_eq!(destination.as_deref(), Some(dir.to_str().unwrap()));
    assert_eq!(
        tree(&dir),
        ["Volume 01.cbz", "Volume 02.cbz", "Volume 03.cbz"]
    );
}

#[tokio::test]
async fn a_volume_without_comicinfo_fits_by_its_name_and_joins_the_series_folder() {
    let r = rig().await;
    let files = r.seed(&[("Scans/Berserk - Volume 04.cbr", data(80, 2))]);
    let id = r.comic_download(&files, r#"["4"]"#).await;
    // The library has volume 1 already, in a folder of its own naming.
    let existing = r.local.path().join("comics/Berserk Colour Edition");
    std::fs::create_dir_all(&existing).unwrap();
    std::fs::write(existing.join("v01.cbz"), b"one").unwrap();
    sqlx::raw_sql(
        "INSERT INTO book_series (id, key, name) VALUES (1, 'berserk colored', 'Berserk (Colored)');
         INSERT INTO book_works (id, key, title, series_id, series_order)
             VALUES (1, 'w1', 'Berserk 1', 1, 1);
         INSERT INTO book_editions (library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title)
             VALUES (6, 'Berserk Colour Edition/v01.cbz', 'cbz', 3, 0, 1, 1, 1, 1, 'Berserk 1');",
    )
    .execute(&r.pool)
    .await
    .unwrap();
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    let (state, message, ..) = r.state(id).await;
    assert_eq!(state, "imported", "{message:?}");
    assert_eq!(tree(&existing), ["Volume 04.cbr", "v01.cbz"]);
}

#[tokio::test]
async fn nothing_is_copied_into_an_empty_comics_folder() {
    let r = rig().await;
    let files = r.seed(&[("Scans/Berserk - Volume 04.cbr", data(80, 2))]);
    let id = r.comic_download(&files, r#"["4"]"#).await;
    let comics = r.local.path().join("comics");
    std::fs::remove_file(comics.join(".keep")).unwrap();
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    let (state, message, ..) = r.state(id).await;
    assert_eq!(state, "completed");
    assert!(message.unwrap().contains("is the share mounted"));
    assert_eq!(std::fs::read_dir(&comics).unwrap().count(), 0);
}
