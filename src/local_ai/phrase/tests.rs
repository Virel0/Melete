use super::*;

#[test]
fn people_are_named_in_full_and_everyone_of_a_name_counts() {
    let known = vec![
        (1, "Bill Murray".to_owned()),
        (2, "Gérard Depardieu".to_owned()),
        (3, "Cher".to_owned()),
        (4, "John Smith".to_owned()),
        (5, "John Smith".to_owned()),
        (6, "Bill Murrayson".to_owned()),
    ];
    assert_eq!(people("comedies with bill murray", &known), [vec![1]]);
    assert_eq!(people("films avec Gerard Depardieu", &known), [vec![2]]);
    assert_eq!(
        people("john smith and bill murray", &known),
        [vec![1], vec![4, 5]]
    );
    // A one-word name is too often a word.
    assert!(people("a film with cher", &known).is_empty());
    assert!(people("bill murrays", &known).is_empty());
}

#[tokio::test]
async fn titles_fit_every_filter_but_genres_which_are_any() {
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(
        r#"INSERT INTO libraries (id, name, kind, path) VALUES (1, 'films', 'movies', '/m');
           INSERT INTO tmdb_movies (tmdb_id, title, year, runtime_minutes, genres, fetched_at) VALUES
               (1, 'Groundhog Day', 1993, 101, '["Comedy", "Romance"]', 0),
               (2, 'Lost in Translation', 2003, 102, '["Drama", "Comedy"]', 0),
               (3, 'Ghostbusters', 1984, 105, '["Comedy", "Fantasy"]', 0),
               (4, 'Long comedy', 1995, 190, '["Comedy"]', 0),
               (5, 'Quiet drama', 1996, 95, '["Drama"]', 0),
               (6, 'Not here', 1994, 90, '["Comedy"]', 0);
           INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation,
               match_status, match_tmdb_id) VALUES
               (1, 1, 'a', 'a', 1, 'matched', 1), (2, 1, 'b', 'b', 1, 'matched', 2),
               (3, 1, 'c', 'c', 1, 'matched', 3), (4, 1, 'd', 'd', 1, 'matched', 4),
               (5, 1, 'e', 'e', 1, 'matched', 5);
           INSERT INTO tmdb_people (id, name) VALUES (10, 'Bill Murray'), (11, 'Someone Else');
           INSERT INTO tmdb_credits (movie_tmdb_id, person_id, role, position) VALUES
               (1, 10, 'cast', 0), (2, 10, 'cast', 0), (3, 10, 'cast', 1), (6, 10, 'cast', 0),
               (4, 11, 'cast', 0);"#,
    )
    .execute(&pool)
    .await
    .unwrap();
    let read = read(
        &pool,
        TitleKind::Movie,
        "90s comedies with Bill Murray under two hours",
    );
    let filters = read.await.unwrap();
    assert_eq!(
        filters,
        Filters {
            from: Some(1990),
            to: Some(1999),
            shortest: None,
            longest: Some(120),
            genres: vec!["Comedy".to_owned()],
            people: vec![vec![10]],
        }
    );
    let fit = fitting(&pool, TitleKind::Movie, &filters).await.unwrap();
    // Not Lost in Translation (2003), Ghostbusters (1984) or the long one; Not here isn't in
    // the library, so neither its genre nor Bill Murray in it were known, but it fits.
    assert_eq!(fit, HashSet::from([1, 6]));

    // Someone Else isn't credited in the library's comedies of the nineties under two hours.
    let filters = read_alone(&pool, "comedies with someone else under 2 hours").await;
    assert!(
        fitting(&pool, TitleKind::Movie, &filters)
            .await
            .unwrap()
            .is_empty()
    );

    // Genres are any of those named.
    let filters = read_alone(&pool, "a drama or a comedy").await;
    assert_eq!(
        fitting(&pool, TitleKind::Movie, &filters)
            .await
            .unwrap()
            .len(),
        6
    );
    assert!(read_alone(&pool, "a heist in space").await.is_empty());
}

async fn read_alone(pool: &SqlitePool, phrase: &str) -> Filters {
    read(pool, TitleKind::Movie, phrase).await.unwrap()
}
