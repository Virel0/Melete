//! Who's in a title and who made it, and a person's titles in the library, from TMDB's data for
//! the titles in the library. Kept out of the browse lists, so those stay as cheap as they are.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Extension, Json, Router, middleware};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;

use super::ApiError;
use super::auth::{AppState, CurrentUser, require_user};
use super::media::artwork_url;
use crate::access::Access;
use crate::collection::{Title, Which};
use crate::search_keys::{closeness, compared, fold};

/// The size people's pictures are given at.
pub(super) const PROFILE_SIZE: &str = "w185";
/// Every size they're served at: `h632` for a large screen.
pub(super) const PROFILE_SIZES: &[&str] = &[PROFILE_SIZE, "h632"];

/// A title's credits and a person's titles, for everyone signed in.
pub fn routes(pool: SqlitePool) -> Router {
    let auth = AppState {
        pool: pool.clone(),
        limiter: Arc::default(),
    };
    Router::new()
        .route("/api/v1/movies/{id}/credits", get(movie_credits))
        .route("/api/v1/series/{id}/credits", get(series_credits))
        .route("/api/v1/people", get(people))
        .route("/api/v1/people/{id}", get(person))
        .route_layer(middleware::from_fn_with_state(auth, require_user))
        .with_state(pool)
}

/// A movie's TMDB id, and its collection's id, name and poster.
type MovieRow = (Option<i64>, Option<i64>, Option<String>, Option<String>);
/// A credit: the person's id, name and picture, and their role, character and job.
type CreditRow = (
    i64,
    String,
    Option<String>,
    String,
    Option<String>,
    Option<String>,
);
/// A person's title: its kind, id, title, year and poster, and their role and what they did.
type TitleRow = (
    String,
    i64,
    String,
    Option<i64>,
    Option<String>,
    String,
    Option<String>,
);

fn not_found(what: &str) -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, format!("no such {what}"))
}

async fn movie_credits(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let row: Option<MovieRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT t.tmdb_id, c.id, c.name, c.poster_path FROM movies m
         LEFT JOIN tmdb_movies t ON t.tmdb_id = m.match_tmdb_id
         LEFT JOIN tmdb_collections c ON c.id = t.collection_id
         WHERE m.id = ? AND m.missing_since IS NULL AND {}",
        current.access.movie_sql("m")
    )))
    .bind(id)
    .fetch_optional(&pool)
    .await?;
    let Some((tmdb_id, collection, name, poster)) = row else {
        return Err(not_found("movie"));
    };
    let mut collections = Vec::new();
    let collection = match (collection, name) {
        (Some(id), Some(name)) => {
            collections.push(json!({ "id": id, "made": false, "name": name }));
            json!({ "id": id, "name": name, "poster": artwork_url("w342", poster) })
        }
        _ => Value::Null,
    };
    collections.extend(part_of(&pool, Title::Movie(id)).await?);
    credits(&pool, "movie_tmdb_id", tmdb_id, (collection, collections)).await
}

async fn series_credits(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let row: Option<(Option<i64>,)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT t.tmdb_id FROM series s LEFT JOIN tmdb_series t ON t.tmdb_id = s.match_tmdb_id
         WHERE s.id = ? AND s.missing_since IS NULL AND {}",
        current.access.series_sql("s")
    )))
    .bind(id)
    .fetch_optional(&pool)
    .await?;
    let Some((tmdb_id,)) = row else {
        return Err(not_found("series"));
    };
    let collections = part_of(&pool, Title::Series(id)).await?;
    credits(&pool, "series_tmdb_id", tmdb_id, (Value::Null, collections)).await
}

/// The collections an admin added a title to, as `{ id, made, name }`.
async fn part_of(pool: &SqlitePool, title: Title) -> Result<Vec<Value>, ApiError> {
    Ok(crate::collection::of_title(pool, title)
        .await?
        .into_iter()
        .map(|(which, name)| match which {
            Which::Made(id) => json!({ "id": id, "made": true, "name": name }),
            Which::Tmdb(id) => json!({ "id": id, "made": false, "name": name }),
        })
        .collect())
}

/// A title's cast and crew in billing order (none when it isn't matched or they aren't
/// fetched yet), with TMDB's collection of a film and every collection it's in.
async fn credits(
    pool: &SqlitePool,
    column: &str,
    tmdb_id: Option<i64>,
    (collection, collections): (Value, Vec<Value>),
) -> Result<Json<Value>, ApiError> {
    let rows: Vec<CreditRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT p.id, p.name, p.profile_path, c.role, c.character, c.job
             FROM tmdb_credits c JOIN tmdb_people p ON p.id = c.person_id
             WHERE c.{column} = ? ORDER BY c.position"
    )))
    .bind(tmdb_id)
    .fetch_all(pool)
    .await?;
    let (mut cast, mut crew) = (Vec::new(), Vec::new());
    for (id, name, profile, role, character, job) in rows {
        let profile = artwork_url(PROFILE_SIZE, profile);
        if role == "cast" {
            cast.push(json!({ "person_id": id, "name": name, "character": character, "profile": profile }));
        } else {
            crew.push(json!({ "person_id": id, "name": name, "job": job, "profile": profile }));
        }
    }
    Ok(Json(
        json!({ "cast": cast, "crew": crew, "collection": collection, "collections": collections }),
    ))
}

/// `GET /api/v1/people`'s options.
#[derive(Deserialize)]
struct PeopleQuery {
    q: String,
    limit: Option<i64>,
}

/// The people called `q` with a title in the library that the user may see: whose name fits it
/// closest first, then who has the most titles here. Accents and punctuation don't count.
async fn people(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Query(query): Query<PeopleQuery>,
) -> Result<Json<Vec<Value>>, ApiError> {
    let limit = query.limit.unwrap_or(10);
    if !(1..=50).contains(&limit) || query.q.chars().count() > 200 {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "limit is 1 to 50, and q up to 200 characters",
        ));
    }
    let wanted = fold(&query.q);
    if wanted.is_empty() {
        return Ok(Json(Vec::new()));
    }
    let names: Vec<(i64, String)> = sqlx::query_as("SELECT id, name FROM tmdb_people")
        .fetch_all(&pool)
        .await?;
    let compared = compared(&query.q);
    // Each one called so, with how closely.
    let called: serde_json::Map<String, Value> = names
        .into_iter()
        .filter(|(_, name)| fold(name).contains(&wanted))
        .map(|(id, name)| (id.to_string(), json!(closeness(&name, &compared))))
        .collect();
    let rows: Vec<(i64, String, Option<String>, i64)> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT p.id, p.name, p.profile_path, count(*) AS titles
             FROM (SELECT c.person_id, 'movie' AS kind, x.id
                   FROM tmdb_credits c JOIN movies x ON x.match_tmdb_id = c.movie_tmdb_id
                       AND x.missing_since IS NULL
                   WHERE c.person_id IN (SELECT CAST(key AS INTEGER) FROM json_each(?1)) AND {}
                   UNION
                   SELECT c.person_id, 'series', x.id
                   FROM tmdb_credits c JOIN series x ON x.match_tmdb_id = c.series_tmdb_id
                       AND x.missing_since IS NULL
                   WHERE c.person_id IN (SELECT CAST(key AS INTEGER) FROM json_each(?1)) AND {}) t
             JOIN tmdb_people p ON p.id = t.person_id
             GROUP BY p.id
             ORDER BY (SELECT value FROM json_each(?1) WHERE key = CAST(p.id AS TEXT)),
                 titles DESC, p.name COLLATE NOCASE, p.id
             LIMIT ?2",
            current.access.movie_sql("x"),
            current.access.series_sql("x"),
        )))
        .bind(Value::from(called).to_string())
        .bind(limit)
        .fetch_all(&pool)
        .await?;
    let found = rows.into_iter().map(|(id, name, profile, titles)| {
        json!({ "id": id, "name": name, "profile": artwork_url(PROFILE_SIZE, profile), "titles": titles })
    });
    Ok(Json(found.collect()))
}

/// A person and their titles in the library that the user may see, newest first, with what they
/// did in each; 404 when the user may see none of them.
async fn person(
    State(pool): State<SqlitePool>,
    Extension(current): Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let found: Option<(String, Option<String>)> =
        sqlx::query_as("SELECT name, profile_path FROM tmdb_people WHERE id = ?")
            .bind(id)
            .fetch_optional(&pool)
            .await?;
    let Some((name, profile)) = found else {
        return Err(not_found("person"));
    };
    let rows = titles_of(&pool, &current.access, id).await?;
    if rows.is_empty() {
        return Err(not_found("person"));
    }
    let mut titles: Vec<Value> = Vec::with_capacity(rows.len());
    for (kind, title_id, title, year, poster, role, detail) in rows {
        let entry = match titles
            .iter_mut()
            .find(|t| t["kind"] == kind && t["id"] == title_id)
        {
            Some(entry) => entry,
            None => {
                titles.push(
                    json!({ "kind": kind, "id": title_id, "title": title, "year": year,
                    "poster": artwork_url("w342", poster), "characters": [], "jobs": [] }),
                );
                titles.last_mut().expect("just pushed")
            }
        };
        let list = if role == "cast" { "characters" } else { "jobs" };
        if let (Some(detail), Some(items)) = (detail, entry[list].as_array_mut())
            && !items.contains(&Value::from(detail.as_str()))
        {
            items.push(Value::from(detail));
        }
    }
    Ok(Json(json!({
        "id": id,
        "name": name,
        "profile": artwork_url(PROFILE_SIZE, profile),
        "titles": titles,
    })))
}

/// A person's titles in the library that the user may see, with what they did in each.
async fn titles_of(pool: &SqlitePool, access: &Access, id: i64) -> Result<Vec<TitleRow>, ApiError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT 'movie', x.id, t.title, t.year, COALESCE(x.local_poster_key, t.poster_path),
             c.role, COALESCE(c.character, c.job)
         FROM tmdb_credits c JOIN tmdb_movies t ON t.tmdb_id = c.movie_tmdb_id
         JOIN movies x ON x.match_tmdb_id = t.tmdb_id AND x.missing_since IS NULL
         WHERE c.person_id = ?1 AND {}
         UNION ALL
         SELECT 'series', x.id, t.name, t.year, COALESCE(x.local_poster_key, t.poster_path),
             c.role, COALESCE(c.character, c.job)
         FROM tmdb_credits c JOIN tmdb_series t ON t.tmdb_id = c.series_tmdb_id
         JOIN series x ON x.match_tmdb_id = t.tmdb_id AND x.missing_since IS NULL
         WHERE c.person_id = ?1 AND {}
         ORDER BY 4 DESC, 3, 2",
        access.movie_sql("x"),
        access.series_sql("x"),
    )))
    .bind(id)
    .fetch_all(pool)
    .await?)
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, header};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    use super::*;

    async fn get(app: &Router, token: &str, uri: &str) -> (StatusCode, Value) {
        let request = Request::get(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    #[tokio::test]
    async fn titles_say_who_made_them_and_people_their_titles() {
        let pool = crate::db::open_in_memory().await;
        sqlx::raw_sql(
            "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'm', 'movies', '/m'),
                 (2, 's', 'shows', '/s');
             INSERT INTO tmdb_collections (id, name, poster_path)
                 VALUES (2344, 'The Matrix Collection', '/coll.jpg');
             INSERT INTO tmdb_movies (tmdb_id, title, year, poster_path, fetched_at, collection_id)
                 VALUES (603, 'The Matrix', 1999, '/m.jpg', 0, 2344),
                        (604, 'The Matrix Reloaded', 2003, NULL, 0, 2344);
             INSERT INTO tmdb_series (tmdb_id, name, year, fetched_at)
                 VALUES (1396, 'A Show', 2008, 0);
             INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation,
                 match_status, match_tmdb_id) VALUES
                 (1, 1, 'The Matrix', 'The Matrix', 1, 'matched', 603),
                 (2, 1, 'Unmatched', 'Unmatched', 1, NULL, NULL);
             INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation,
                 match_status, match_tmdb_id) VALUES (1, 2, 'A Show', 'A Show', 1, 'matched', 1396);
             INSERT INTO tmdb_people (id, name, profile_path) VALUES
                 (6384, 'Keanu Reeves', '/keanu.jpg'), (9339, 'Lana Wachowski', NULL);
             INSERT INTO tmdb_credits (movie_tmdb_id, series_tmdb_id, person_id, role, character,
                 job, position) VALUES
                 (603, NULL, 9339, 'crew', NULL, 'Director', 0),
                 (603, NULL, 6384, 'cast', 'Neo', NULL, 1),
                 (604, NULL, 6384, 'cast', 'Neo', NULL, 0),
                 (NULL, 1396, 6384, 'cast', 'Himself', NULL, 0);",
        )
        .execute(&pool)
        .await
        .unwrap();
        let user = crate::auth::testing::user(&pool, "u", false).await;
        let (_, token) =
            crate::auth::issue_token(&pool, user.id, crate::auth::TokenKind::Session, "t")
                .await
                .unwrap();
        let app = routes(pool.clone());

        let (status, credits) = get(&app, &token, "/api/v1/movies/1/credits").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            credits,
            json!({
                "cast": [{ "person_id": 6384, "name": "Keanu Reeves", "character": "Neo",
                           "profile": "/api/v1/artwork/w185/keanu.jpg" }],
                "crew": [{ "person_id": 9339, "name": "Lana Wachowski", "job": "Director",
                           "profile": null }],
                "collection": { "id": 2344, "name": "The Matrix Collection",
                                "poster": "/api/v1/artwork/w342/coll.jpg" },
                "collections": [{ "id": 2344, "made": false, "name": "The Matrix Collection" }],
            })
        );
        let (_, unmatched) = get(&app, &token, "/api/v1/movies/2/credits").await;
        assert_eq!(
            unmatched,
            json!({ "cast": [], "crew": [], "collection": null, "collections": [] })
        );
        let (_, show) = get(&app, &token, "/api/v1/series/1/credits").await;
        assert_eq!(show["cast"][0]["character"], "Himself");
        assert_eq!(show["collection"], Value::Null);

        // A series an admin added to TMDB's collection, and to one made in Melete, says so.
        crate::collection::add(&pool, Which::Tmdb(2344), Title::Series(1))
            .await
            .unwrap()
            .unwrap();
        let made = crate::collection::create(&pool, "Everything Neo")
            .await
            .unwrap()
            .unwrap();
        crate::collection::add(&pool, Which::Made(made), Title::Series(1))
            .await
            .unwrap()
            .unwrap();
        let (_, show) = get(&app, &token, "/api/v1/series/1/credits").await;
        assert_eq!(
            show["collections"],
            json!([
                { "id": made, "made": true, "name": "Everything Neo" },
                { "id": 2344, "made": false, "name": "The Matrix Collection" },
            ]),
            "by name"
        );

        let (status, keanu) = get(&app, &token, "/api/v1/people/6384").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(keanu["name"], "Keanu Reeves");
        let titles: Vec<(&str, i64, &str)> = keanu["titles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| {
                (
                    t["kind"].as_str().unwrap(),
                    t["id"].as_i64().unwrap(),
                    t["title"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            titles,
            [("series", 1, "A Show"), ("movie", 1, "The Matrix")],
            "newest first, and only what's in the library"
        );
        assert_eq!(keanu["titles"][1]["characters"], json!(["Neo"]));
        for missing in [
            "/api/v1/people/1",
            "/api/v1/movies/9/credits",
            "/api/v1/series/9/credits",
        ] {
            assert_eq!(
                get(&app, &token, missing).await.0,
                StatusCode::NOT_FOUND,
                "{missing}"
            );
        }
    }

    #[tokio::test]
    async fn people_are_found_by_name_among_the_titles_one_may_see() {
        let pool = crate::db::open_in_memory().await;
        sqlx::raw_sql(
            "INSERT INTO libraries (id, name, kind, path) VALUES (1, 'm', 'movies', '/m'),
                 (2, 's', 'shows', '/s');
             INSERT INTO tmdb_movies (tmdb_id, title, year, fetched_at)
                 VALUES (1, 'One', 2001, 0), (2, 'Two', 2002, 0), (3, 'Not here', 2003, 0);
             INSERT INTO tmdb_series (tmdb_id, name, year, fetched_at) VALUES (9, 'A Show', 2008, 0);
             INSERT INTO movies (id, library_id, rel_path, parsed_title, seen_generation,
                 match_status, match_tmdb_id) VALUES
                 (1, 1, 'One', 'One', 1, 'matched', 1), (2, 1, 'Two', 'Two', 1, 'matched', 2);
             INSERT INTO series (id, library_id, rel_path, parsed_title, seen_generation,
                 match_status, match_tmdb_id) VALUES (1, 2, 'A Show', 'A Show', 1, 'matched', 9);
             INSERT INTO tmdb_people (id, name, profile_path) VALUES
                 (10, 'Zoé Alder', '/zoe.jpg'), (11, 'Maria Zoe', NULL), (12, 'Zoe Elsewhere', NULL),
                 (13, 'Zoe Brook', NULL);
             INSERT INTO tmdb_credits (movie_tmdb_id, series_tmdb_id, person_id, role, character,
                 job, position) VALUES
                 (1, NULL, 13, 'cast', 'A', NULL, 0),
                 (1, NULL, 10, 'cast', 'B', NULL, 1), (1, NULL, 10, 'crew', NULL, 'Director', 0),
                 (2, NULL, 10, 'cast', 'B', NULL, 0), (NULL, 9, 10, 'cast', 'B', NULL, 0),
                 (1, NULL, 11, 'cast', 'C', NULL, 2), (2, NULL, 11, 'cast', 'C', NULL, 1),
                 (3, NULL, 12, 'cast', 'D', NULL, 0);",
        )
        .execute(&pool)
        .await
        .unwrap();
        let user = crate::auth::testing::user(&pool, "u", false).await;
        let (_, token) =
            crate::auth::issue_token(&pool, user.id, crate::auth::TokenKind::Session, "t")
                .await
                .unwrap();
        let app = routes(pool.clone());
        let names = |found: Value| -> Vec<(String, i64)> {
            found
                .as_array()
                .unwrap()
                .iter()
                .map(|p| {
                    (
                        p["name"].as_str().unwrap().into(),
                        p["titles"].as_i64().unwrap(),
                    )
                })
                .collect()
        };
        let (status, found) = get(&app, &token, "/api/v1/people?q=zoe").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(found[0]["profile"], "/api/v1/artwork/w185/zoe.jpg");
        assert_eq!(
            names(found),
            [
                ("Zoé Alder".into(), 3),
                ("Zoe Brook".into(), 1),
                ("Maria Zoe".into(), 2)
            ],
            "whose name starts so first, each title once, no one whose titles aren't here"
        );
        let (_, one) = get(&app, &token, "/api/v1/people?q=zoe&limit=1").await;
        assert_eq!(names(one).len(), 1);
        // Someone called just that comes first, however few titles they have.
        let (_, exact) = get(&app, &token, "/api/v1/people?q=zoe%20brook&limit=1").await;
        assert_eq!(names(exact), [("Zoe Brook".into(), 1)]);
        sqlx::raw_sql("UPDATE tmdb_people SET name = 'Zoe' WHERE id = 13")
            .execute(&pool)
            .await
            .unwrap();
        let (_, one) = get(&app, &token, "/api/v1/people?q=zoe&limit=1").await;
        assert_eq!(names(one), [("Zoe".into(), 1)]);
        let (_, none) = get(&app, &token, "/api/v1/people?q=%20-").await;
        assert_eq!(none, json!([]));
        assert_eq!(
            get(&app, &token, "/api/v1/people?q=zoe&limit=0").await.0,
            StatusCode::BAD_REQUEST
        );

        // Someone kept from the shows sees the people of the movies, counted by those alone.
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "INSERT INTO user_access (user_id, all_libraries, max_age, updated_at)
                 VALUES ({0}, 0, NULL, 0);
             INSERT INTO user_libraries (user_id, library_id) VALUES ({0}, 1);",
            user.id
        )))
        .execute(&pool)
        .await
        .unwrap();
        let (_, fewer) = get(&app, &token, "/api/v1/people?q=alder").await;
        assert_eq!(names(fewer), [("Zoé Alder".into(), 2)]);
    }
}
