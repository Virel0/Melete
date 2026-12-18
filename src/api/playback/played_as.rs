//! What a file is played as, when the player says: a movie, a series, or one of its episodes. A
//! file that isn't one of its files is refused, so a list drawn before the file was counted as
//! another episode never plays it as this one.

use super::*;

/// The query of `POST /files/{id}/play`: what the file is played as, when the player says.
#[derive(Debug, Default, Deserialize)]
pub(super) struct PlayedAs {
    movie: Option<i64>,
    series: Option<i64>,
    season: Option<i64>,
    episode: Option<i64>,
}

/// A 409 unless library file `file_id` is one of the files of what `asked` names: the movie's;
/// the series'; or, with a season and episode, one of that episode's that its name doesn't give
/// another episode's title for (as the season's episode list leaves such a file out). Asking
/// nothing asks no check; extras aren't checked, being no movie's or episode's files.
pub(super) async fn require_played_as(
    pool: &SqlitePool,
    file_id: i64,
    asked: &PlayedAs,
) -> Result<(), ApiError> {
    if extras::is_extra_id(file_id) {
        return Ok(());
    }
    let its = match *asked {
        PlayedAs {
            movie: None,
            series: None,
            season: None,
            episode: None,
        } => return Ok(()),
        PlayedAs {
            movie: Some(movie),
            series: None,
            season: None,
            episode: None,
        } => of_movie(pool, file_id, movie).await?,
        PlayedAs {
            movie: None,
            series: Some(series),
            season: None,
            episode: None,
        } => of_series(pool, file_id, series).await?,
        PlayedAs {
            movie: None,
            series: Some(series),
            season: Some(season),
            episode: Some(episode),
        } => of_episode(pool, file_id, (series, season, episode)).await?,
        _ => {
            return Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                "say movie, series, or series with season and episode",
            ));
        }
    };
    if its {
        Ok(())
    } else {
        Err(ApiError::reasoned(
            StatusCode::CONFLICT,
            "not_its_file",
            "This file isn't one of that title's or episode's files any more. Go back and play it from its page again.",
        ))
    }
}

async fn of_movie(pool: &SqlitePool, file_id: i64, movie: i64) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM media_files WHERE id = ? AND movie_id = ?)")
        .bind(file_id)
        .bind(movie)
        .fetch_one(pool)
        .await
}

async fn of_series(pool: &SqlitePool, file_id: i64, series: i64) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM media_files WHERE id = ? AND series_id = ?)")
        .bind(file_id)
        .bind(series)
        .fetch_one(pool)
        .await
}

/// Whether the file is numbered as the episode (series, season, episode), alone or with others,
/// and its name gives no other episode's title.
async fn of_episode(
    pool: &SqlitePool,
    file_id: i64,
    (series, season, episode): (i64, i64, i64),
) -> sqlx::Result<bool> {
    let found: Option<(String, Option<i64>, Option<i64>)> = sqlx::query_as(
        "SELECT f.rel_path, s.match_tmdb_id,
             (SELECT e.tmdb_id FROM episodes_in_order e
              WHERE e.series_tmdb_id = s.match_tmdb_id AND e.season = f.season AND e.episode = ?3)
         FROM media_files f JOIN series s ON s.id = f.series_id
         WHERE f.id = ?1 AND f.series_id = ?2 AND f.season = ?4
           AND ?3 BETWEEN f.episode AND coalesce(f.episode_end, f.episode)",
    )
    .bind(file_id)
    .bind(series)
    .bind(episode)
    .bind(season)
    .fetch_optional(pool)
    .await?;
    let Some((rel_path, show, episode_id)) = found else {
        return Ok(false);
    };
    let Some(show) = show else {
        return Ok(true);
    };
    let titles = crate::library::recognise::titles(&mut *pool.acquire().await?, show).await?;
    Ok(
        match crate::library::recognise::told_by_title(&titles, &rel_path) {
            Some(told) => episode_id == Some(told),
            None => true,
        },
    )
}
