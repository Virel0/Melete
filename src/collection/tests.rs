use super::*;

/// Two films in TMDB's collection 10 (one in the library), a film of no collection, a matched
/// series, an unmatched one, and a film gone from the library.
async fn setup() -> SqlitePool {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'films', 'movies', '/f'),
             (2, 'shows', 'shows', '/s');
         INSERT INTO tmdb_collections (id, name, poster_path) VALUES (10, 'Saga Collection', NULL);
         INSERT INTO tmdb_movies (tmdb_id, title, year, release_date, poster_path, fetched_at,
             collection_id) VALUES
             (101, 'Saga One', 2001, '2001-05-01', '/one.jpg', 0, 10),
             (102, 'Elsewhere', 1999, '1999-01-01', '/else.jpg', 0, NULL),
             (103, 'Gone', 2003, '2003-01-01', NULL, 0, NULL);
         INSERT INTO tmdb_series (tmdb_id, name, year, first_air_date, poster_path, fetched_at)
             VALUES (201, 'Saga Show', 2000, '2000-02-02', '/show.jpg', 0);
         INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation, match_status,
             match_tmdb_id, missing_since) VALUES
             (1, 1, 'Saga One', 'Saga One', 1, 'matched', 101, NULL),
             (2, 1, 'Elsewhere', 'Elsewhere', 1, 'matched', 102, NULL),
             (3, 1, 'Gone', 'Gone', 1, 'matched', 103, 5);
         INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation, match_status,
             match_tmdb_id) VALUES
             (1, 2, 'Saga Show', 'Saga Show', 1, 'matched', 201),
             (2, 2, 'Unknown Show', 'Unknown Show', 1, 'unmatched', NULL);",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool
}

#[tokio::test]
async fn a_made_collection_holds_films_and_series_and_deleting_it_keeps_them() {
    let pool = setup().await;
    let everything = Access::everything();
    assert!(matches!(
        create(&pool, "  ").await.unwrap(),
        Err(Refused::Invalid(_))
    ));
    let id = create(&pool, " Saga and more ").await.unwrap().unwrap();
    assert_eq!(
        name(&pool, id).await.unwrap().as_deref(),
        Some("Saga and more")
    );

    let made = Which::Made(id);
    add(&pool, made, Title::Movie(2)).await.unwrap().unwrap();
    add(&pool, made, Title::Series(1)).await.unwrap().unwrap();
    // Added twice, it's there once.
    add(&pool, made, Title::Series(1)).await.unwrap().unwrap();
    assert_eq!(
        add(&pool, made, Title::Movie(3)).await.unwrap(),
        Err(Refused::NoTitle)
    );
    assert_eq!(
        add(&pool, made, Title::Movie(99)).await.unwrap(),
        Err(Refused::NoTitle)
    );
    assert!(matches!(
        add(&pool, made, Title::Series(2)).await.unwrap(),
        Err(Refused::Invalid(_))
    ));
    assert_eq!(
        add(&pool, Which::Made(id + 1), Title::Movie(2))
            .await
            .unwrap(),
        Err(Refused::NotFound)
    );

    assert_eq!(films(&pool, made, &everything).await.unwrap()[0].id, 102);
    assert_eq!(series(&pool, made, &everything).await.unwrap()[0].id, 201);
    let listed = summaries(&pool, &everything, false).await.unwrap();
    assert_eq!(
        (
            listed.len(),
            listed[0].films,
            listed[0].series,
            listed[0].poster_path.as_deref()
        ),
        (1, 1, 1, Some("/else.jpg")),
        "the earliest title's poster"
    );
    assert_eq!(
        of_title(&pool, Title::Series(1)).await.unwrap(),
        [(made, "Saga and more".into())]
    );

    rename(&pool, id, "Saga").await.unwrap().unwrap();
    remove(&pool, made, Title::Movie(2)).await.unwrap().unwrap();
    assert_eq!(
        remove(&pool, made, Title::Movie(2)).await.unwrap(),
        Err(Refused::NoTitle)
    );
    delete(&pool, id).await.unwrap().unwrap();
    assert_eq!(delete(&pool, id).await.unwrap(), Err(Refused::NotFound));
    let titles: i64 =
        sqlx::query_scalar("SELECT (SELECT count(*) FROM movies) + (SELECT count(*) FROM series)")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(titles, 5, "no title leaves the library");
}

#[tokio::test]
async fn a_series_joins_tmdbs_collection_and_its_row_goes_with_its_last_series() {
    let pool = setup().await;
    let everything = Access::everything();
    let saga = Which::Tmdb(10);
    assert!(matches!(
        add(&pool, saga, Title::Movie(2)).await.unwrap(),
        Err(Refused::Invalid(_))
    ));
    assert_eq!(
        add(&pool, Which::Tmdb(11), Title::Series(1)).await.unwrap(),
        Err(Refused::NotFound)
    );
    add(&pool, saga, Title::Series(1)).await.unwrap().unwrap();
    assert_eq!(series(&pool, saga, &everything).await.unwrap()[0].id, 201);
    assert_eq!(
        of_title(&pool, Title::Series(1)).await.unwrap(),
        [(saga, "Saga Collection".into())]
    );
    // A tied row has no name of its own, and isn't renamed or deleted as a made one is.
    let row: i64 = sqlx::query_scalar("SELECT id FROM collections")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        rename(&pool, row, "Mine").await.unwrap(),
        Err(Refused::NotFound)
    );
    assert_eq!(delete(&pool, row).await.unwrap(), Err(Refused::NotFound));

    remove(&pool, saga, Title::Series(1))
        .await
        .unwrap()
        .unwrap();
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM collections")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rows, 0);
    assert_eq!(
        remove(&pool, saga, Title::Series(1)).await.unwrap(),
        Err(Refused::NoTitle)
    );
}

#[tokio::test]
async fn an_empty_made_collection_is_listed_only_for_whoever_fills_it() {
    let pool = setup().await;
    create(&pool, "To fill").await.unwrap().unwrap();
    assert!(
        summaries(&pool, &Access::everything(), false)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        summaries(&pool, &Access::everything(), true)
            .await
            .unwrap()
            .len(),
        1
    );
}
