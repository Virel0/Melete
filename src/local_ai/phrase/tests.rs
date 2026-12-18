use super::*;

#[test]
fn years_are_read_only_with_a_word_saying_how() {
    assert_eq!(years("comedies from the 90s"), (Some(1990), Some(1999)));
    assert_eq!(years("a 1980s thriller"), (Some(1980), Some(1989)));
    assert_eq!(years("'80s and '90s action"), (Some(1980), Some(1999)));
    assert_eq!(years("2000s heists"), (Some(2000), Some(2009)));
    assert_eq!(years("something from the 20s"), (Some(2020), Some(2029)));
    assert_eq!(years("les films des années 70"), (Some(1970), Some(1979)));
    assert_eq!(years("années 1960"), (Some(1960), Some(1969)));
    assert_eq!(years("a film made in 1999"), (Some(1999), Some(1999)));
    assert_eq!(
        years("westerns between 1950 and 1965"),
        (Some(1950), Some(1965))
    );
    assert_eq!(years("entre 2005 et 2001"), (Some(2001), Some(2005)));
    assert_eq!(years("1990-1995 dramas"), (Some(1990), Some(1995)));
    assert_eq!(years("sci-fi after 2010"), (Some(2011), None));
    assert_eq!(years("since 2010"), (Some(2010), None));
    assert_eq!(years("avant 1980"), (None, Some(1979)));
    assert_eq!(
        years("after 1990 but before 2000"),
        (Some(1991), Some(1999))
    );
    // A decade in words.
    assert_eq!(
        years("upbeat rock from the nineties"),
        (Some(1990), Some(1999))
    );
    assert_eq!(years("Sixties soul"), (Some(1960), Some(1969)));
    assert_eq!(years("eighties and nineties pop"), (Some(1980), Some(1999)));
    assert_eq!(years("noughties indie"), (Some(2000), Some(2009)));
    assert_eq!(
        years("du jazz des années quatre-vingt-dix"),
        (Some(1990), Some(1999))
    );
    assert_eq!(years("les années soixante-dix"), (Some(1970), Some(1979)));
    assert_eq!(years("années soixante"), (Some(1960), Some(1969)));
    assert_eq!(years("les années quatre-vingts"), (Some(1980), Some(1989)));
    assert_eq!(years("années cinquante"), (Some(1950), Some(1959)));
    // Twenties is as often an age.
    assert_eq!(years("songs for my twenties"), (None, None));
    // A year alone is a title's as often as not.
    assert_eq!(years("like 2001 a space odyssey"), (None, None));
    assert_eq!(years("blade runner 2049"), (None, None));
    assert_eq!(years("100s of dogs"), (None, None));
    assert_eq!(years("a heist in space"), (None, None));
}

#[test]
fn running_times_say_how_long_at_most_or_at_least() {
    assert_eq!(minutes("comedies under two hours"), (None, Some(120)));
    assert_eq!(minutes("less than 90 minutes"), (None, Some(90)));
    assert_eq!(minutes("under an hour and a half"), (None, Some(90)));
    assert_eq!(minutes("max 1h30"), (None, Some(90)));
    assert_eq!(minutes("under 1.5 hours"), (None, Some(90)));
    assert_eq!(minutes("over 3 hours"), (Some(180), None));
    assert_eq!(minutes("at least 100 min"), (Some(100), None));
    assert_eq!(minutes("moins de deux heures"), (None, Some(120)));
    assert_eq!(minutes("moins d'une heure et demie"), (None, Some(90)));
    assert_eq!(minutes("plus de 2h"), (Some(120), None));
    assert_eq!(minutes("pas plus de 100 minutes"), (None, Some(100)));
    assert_eq!(
        minutes("at least 90 minutes and under 2 hours"),
        (Some(90), Some(120))
    );
    // Saying what's too long is saying how long at most.
    assert_eq!(minutes("nothing over 5 minutes"), (None, Some(5)));
    assert_eq!(minutes("not over two hours"), (None, Some(120)));
    assert_eq!(minutes("no longer than 90 minutes"), (None, Some(90)));
    assert_eq!(minutes("pas plus de 6 minutes"), (None, Some(6)));
    assert_eq!(minutes("longer than 2 hours"), (Some(120), None));
    assert_eq!(minutes("over a heist"), (None, None));
    assert_eq!(minutes("a two hour heist"), (None, None));
}

#[test]
fn genres_are_the_librarys_named_in_any_form() {
    let known: Vec<String> = [
        "Comedy",
        "Science Fiction",
        "Animation",
        "Documentary",
        "Family",
        "Drama",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    assert_eq!(genres("90s comedies", &known), ["Comedy"]);
    assert_eq!(
        genres("a sci-fi comedy", &known),
        ["Comedy", "Science Fiction"]
    );
    assert_eq!(
        genres("animated documentaries", &known),
        ["Animation", "Documentary"]
    );
    assert_eq!(genres("a family drama", &known), ["Family", "Drama"]);
    assert!(genres("a heist in space", &known).is_empty());
    // Not inside other words.
    assert!(genres("dramatic heists", &known).is_empty());
}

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
