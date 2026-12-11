//! How torrents from an indexer are seeded once what they brought is in the library: as the
//! general setting says (the default), removed at once (a public tracker), or seeded to a share
//! ratio or a time first (a private tracker).

use super::*;

/// An indexer's seeding, as the API shows it and an admin sets it.
#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seeding {
    /// "public": removed from Deluge once imported; "private": seeded to `ratio` or `hours`
    /// first. None: as the general setting for imported torrents says.
    pub tracker: Option<String>,
    /// For a private tracker, the share ratio to seed to.
    pub ratio: Option<f64>,
    /// For a private tracker, the hours to seed for; with a ratio too, whichever comes first.
    pub hours: Option<f64>,
}

/// An indexer's seeding, with which indexer it is.
#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct IndexerSeeding {
    /// The indexer's row id.
    pub id: i64,
    /// "public", "private", or None: as the general setting says.
    pub tracker: Option<String>,
    /// For a private tracker, the share ratio to seed to.
    pub ratio: Option<f64>,
    /// For a private tracker, the hours to seed for.
    pub hours: Option<f64>,
}

/// Every indexer's seeding, by id.
pub async fn seedings(pool: &SqlitePool) -> sqlx::Result<Vec<IndexerSeeding>> {
    sqlx::query_as(
        "SELECT id, tracker, seed_ratio AS ratio, seed_hours AS hours FROM indexers ORDER BY id",
    )
    .fetch_all(pool)
    .await
}

/// Why an indexer's seeding wasn't set.
#[derive(Debug, PartialEq, Eq)]
pub enum NotSeeded {
    /// There's no indexer with that id.
    NotFound,
    /// What was asked doesn't make sense: why.
    Invalid(&'static str),
}

/// The most a ratio or a number of hours can be.
const SEEDING_MAX: f64 = 1_000_000.0;

/// Sets how torrents from an indexer are seeded. A private tracker needs a ratio, hours or
/// both; a public one, or one left to the general setting, keeps neither.
pub async fn set_seeding(
    pool: &SqlitePool,
    id: i64,
    seeding: &Seeding,
) -> anyhow::Result<Result<(), NotSeeded>> {
    let number =
        |n: Option<f64>| n.is_none_or(|n| n.is_finite() && (0.0..=SEEDING_MAX).contains(&n));
    if !number(seeding.ratio) || !number(seeding.hours) {
        return Ok(Err(NotSeeded::Invalid(
            "a ratio or a number of hours is a number from 0 to 1,000,000",
        )));
    }
    let (ratio, hours) = match seeding.tracker.as_deref() {
        Some("private") if seeding.ratio.is_none() && seeding.hours.is_none() => {
            return Ok(Err(NotSeeded::Invalid(
                "a private tracker needs a ratio or a number of hours to seed for",
            )));
        }
        Some("private") => (seeding.ratio, seeding.hours),
        None | Some("public") if seeding.ratio.is_some() || seeding.hours.is_some() => {
            return Ok(Err(NotSeeded::Invalid(
                "only a private tracker takes a ratio or hours",
            )));
        }
        None | Some("public") => (None, None),
        Some(_) => {
            return Ok(Err(NotSeeded::Invalid(
                "tracker is public, private or null",
            )));
        }
    };
    let changed =
        sqlx::query("UPDATE indexers SET tracker = ?, seed_ratio = ?, seed_hours = ? WHERE id = ?")
            .bind(seeding.tracker.as_deref())
            .bind(ratio)
            .bind(hours)
            .bind(id)
            .execute(pool)
            .await?;
    if changed.rows_affected() == 0 {
        return Ok(Err(NotSeeded::NotFound));
    }
    Ok(Ok(()))
}
