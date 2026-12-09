//! Writing a plan.

use super::*;

/// Writes a plan, in one transaction. Each write keeps what's further along, so a change made
/// since the plan isn't undone; a person given favourites has their favourites' version raised,
/// so the apps hear of them.
///
/// # Errors
///
/// When Melete's database can't be written; then nothing is.
pub async fn apply(melete: &SqlitePool, plan: &Plan) -> anyhow::Result<()> {
    let mut tx = melete.begin().await?;
    let now = unix_now();
    for person in &plan.people {
        let user = person.melete_id;
        if person
            .writes
            .iter()
            .any(|write| matches!(write, Write::FavouriteMovie(_) | Write::FavouriteSeries(_)))
        {
            crate::api::favourites::bump(&mut *tx, user).await?;
        }
        for write in &person.writes {
            match write {
                Write::Watched {
                    file,
                    play_count,
                    at,
                } => {
                    sqlx::query(
                        "INSERT INTO playback_progress (user_id, file_id, position_seconds,
                             watched, play_count, updated_at)
                         VALUES (?1, ?2, 0, 1, ?3, ?4)
                         ON CONFLICT (user_id, file_id) DO UPDATE SET
                             position_seconds =
                                 CASE WHEN watched THEN position_seconds ELSE 0 END,
                             watched = 1,
                             play_count = MAX(play_count, excluded.play_count),
                             updated_at = MAX(updated_at, excluded.updated_at)",
                    )
                    .bind(user)
                    .bind(file)
                    .bind(play_count)
                    .bind(at)
                    .execute(&mut *tx)
                    .await?;
                }
                Write::Position {
                    file,
                    seconds,
                    duration,
                    at,
                } => {
                    sqlx::query(
                        "INSERT INTO playback_progress (user_id, file_id, position_seconds,
                             duration_seconds, updated_at)
                         VALUES (?1, ?2, ?3, ?4, ?5)
                         ON CONFLICT (user_id, file_id) DO UPDATE SET
                             position_seconds = CASE
                                 WHEN watched OR position_seconds >= excluded.position_seconds
                                 THEN position_seconds ELSE excluded.position_seconds END,
                             duration_seconds = COALESCE(duration_seconds,
                                 excluded.duration_seconds),
                             updated_at = CASE
                                 WHEN watched OR position_seconds >= excluded.position_seconds
                                 THEN updated_at ELSE MAX(updated_at, excluded.updated_at) END",
                    )
                    .bind(user)
                    .bind(file)
                    .bind(seconds)
                    .bind(duration)
                    .bind(at)
                    .execute(&mut *tx)
                    .await?;
                }
                Write::FavouriteMovie(movie) => {
                    sqlx::query(
                        "INSERT OR IGNORE INTO favourites (user_id, movie_id, added_at)
                         VALUES (?, ?, ?)",
                    )
                    .bind(user)
                    .bind(movie)
                    .bind(now)
                    .execute(&mut *tx)
                    .await?;
                }
                Write::FavouriteSeries(series) => {
                    sqlx::query(
                        "INSERT OR IGNORE INTO favourites (user_id, series_id, added_at)
                         VALUES (?, ?, ?)",
                    )
                    .bind(user)
                    .bind(series)
                    .bind(now)
                    .execute(&mut *tx)
                    .await?;
                }
            }
        }
    }
    tx.commit().await?;
    Ok(())
}
