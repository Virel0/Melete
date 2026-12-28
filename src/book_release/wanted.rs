//! What a wanted book or comic asks of a release, read from the wanted lists, with the volumes
//! of a comic the comics libraries already have.

use sqlx::SqlitePool;

use super::{Wanted, Wants};

/// The wanted book or audiobook `id`, if there is one.
pub async fn wanted_book(pool: &SqlitePool, id: i64) -> anyhow::Result<Option<Wanted>> {
    let row: Option<(String, String, String, Option<String>)> =
        sqlx::query_as("SELECT kind, title, author, language FROM wanted_books WHERE id = ?")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    let Some((kind, title, author, language)) = row else {
        return Ok(None);
    };
    let rules = super::rules(pool).await?;
    let better = super::better::better_book(pool, id, None, &rules).await?;
    let language = language.or_else(|| better.language.clone());
    Ok(Some(Wanted {
        kind,
        title,
        author: Some(author),
        language,
        colour: None,
        wants: Wants::All,
        have: Vec::new(),
        chapters: None,
        better,
    }))
}

/// The wanted comic series `id`, if there is one. How many volumes the series had when that
/// was first known draws the line between the volumes asked for and new ones: a comic that
/// follows new volumes wants those after it too, as MangaUpdates lists them or release names
/// show them, and one that
/// doesn't wants none of them.
pub async fn wanted_comic(pool: &SqlitePool, id: i64) -> anyhow::Result<Option<Wanted>> {
    Ok(comic_with_count(pool, id).await?.map(|(wanted, _)| wanted))
}

/// The wanted comic series `id` with how many volumes it has now: MangaUpdates' count, else
/// the last volume release names have shown (see [`super::series_volume`]).
pub async fn comic_with_count(
    pool: &SqlitePool,
    id: i64,
) -> anyhow::Result<Option<(Wanted, Option<i64>)>> {
    #[derive(sqlx::FromRow)]
    struct Row {
        title: String,
        colour: Option<String>,
        language: Option<String>,
        wants: String,
        from_order: Option<f64>,
        follow_new: bool,
        volumes_known: Option<i64>,
        count: Option<i64>,
        listed: String,
        have: String,
        key: String,
        chapters_from: Option<f64>,
        chapters_seen: Option<i64>,
    }
    let row: Option<Row> = sqlx::query_as(
        "SELECT w.title, w.colour, w.language, w.wants, w.from_order, w.follow_new,
             w.volumes_known, coalesce(m.volumes, w.volumes_seen) AS count,
             w.key, w.chapters_from, w.chapters_seen,
             (SELECT coalesce(json_group_array(number_order), '[]')
              FROM wanted_comic_volumes WHERE comic_id = w.id) AS listed,
             (SELECT coalesce(json_group_array(DISTINCT k.series_order), '[]') FROM book_series s
              JOIN book_works k ON k.series_id = s.id AND k.series_order IS NOT NULL
                  AND NOT k.chapter
              JOIN book_editions e ON e.work_id = k.id AND e.missing_since IS NULL
              JOIN libraries l ON l.id = e.library_id AND l.kind = 'comics'
              WHERE s.key = w.key) AS have
         FROM wanted_comics w LEFT JOIN mangaupdates_series m ON m.id = w.mu_series_id
         WHERE w.id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let listed: Vec<f64> = serde_json::from_str(&row.listed)?;
    let from = match (row.wants.as_str(), row.from_order) {
        ("from", Some(from)) => Some(from),
        ("listed", _) => None,
        _ => Some(0.0),
    };
    let wants = volumes_wanted(from, listed, row.follow_new, row.volumes_known, row.count);
    let chapters = match row.chapters_from {
        Some(from) => Some(super::chapters_of(pool, &row.key, from, row.chapters_seen).await?),
        None => None,
    };
    let mut wanted = Wanted {
        kind: "comic".to_owned(),
        title: row.title,
        author: None,
        language: row.language,
        colour: row.colour,
        wants,
        have: serde_json::from_str(&row.have)?,
        chapters,
        better: super::better::better_comic(pool, id).await?,
    };
    super::better::only_wanted(&mut wanted);
    Ok(Some((wanted, row.count)))
}

/// Which volumes a comic wants: those `from` on (None: only those `listed`), and those
/// listed; up to the `known` count unless it follows new volumes, and with those past it up to
/// the `count` now when it follows them but asked only for some.
fn volumes_wanted(
    from: Option<f64>,
    mut listed: Vec<f64>,
    follow: bool,
    known: Option<i64>,
    count: Option<i64>,
) -> Wants {
    let numbers = |first: i64, last: i64| (first..=last).map(|v| v as f64);
    match (from, follow, known) {
        (Some(0.0), true, _) => Wants::All,
        (Some(from), true, _) => Wants::From(from, listed),
        (None, true, Some(known)) => {
            listed.extend(numbers(known + 1, count.unwrap_or(known)));
            Wants::Listed(listed)
        }
        (None, _, _) => Wants::Listed(listed),
        // Not following, with the count known then: only the volumes it had.
        (Some(from), false, Some(known)) => {
            if from.fract() != 0.0 {
                listed.push(from);
            }
            listed.extend(numbers((from.ceil() as i64).max(1), known));
            Wants::Listed(listed)
        }
        (Some(0.0), false, None) => Wants::All,
        (Some(from), false, None) => Wants::From(from, listed),
    }
}

/// The volumes a comic wants that no comics library has, when they can be told: None when it
/// wants every volume, or those from one on, and how many the series has isn't known.
pub fn missing_volumes(wanted: &Wanted, count: Option<i64>) -> Option<Vec<f64>> {
    let up_to = |from: f64, count: i64| {
        let mut found: Vec<f64> = ((from.ceil() as i64).max(1)..=count)
            .map(|v| v as f64)
            .collect();
        if from.fract() != 0.0 {
            found.push(from);
        }
        found
    };
    let mut wanted_volumes = match (&wanted.wants, count) {
        (Wants::Listed(listed), _) => listed.clone(),
        (Wants::All, Some(count)) => up_to(1.0, count),
        (Wants::From(from, listed), Some(count)) => {
            let mut found = up_to(*from, count);
            found.extend(listed);
            found
        }
        (_, None) => return None,
    };
    wanted_volumes.retain(|v| !wanted.have.contains(v));
    wanted_volumes.sort_by(f64::total_cmp);
    wanted_volumes.dedup();
    Some(wanted_volumes)
}

#[cfg(test)]
mod tests;
