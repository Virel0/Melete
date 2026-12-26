//! Each person's own order of the titles they've ranked. A title gets its place by a few "which
//! did you like more?" questions, each halving the places it could go; only the order is kept,
//! and scores and tiers follow from it.

use serde::{Deserialize, Serialize};
use sqlx::{SqliteConnection, SqlitePool};

/// The separate lists. Anime takes films too, as the stats pages do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum List {
    Anime,
    Movies,
    Shows,
    Books,
    Albums,
}

/// A kind of title that can be ranked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Movie,
    Series,
    Book,
    /// A manga, a comic or a book series, ranked as one.
    BookSeries,
    Album,
}

impl Kind {
    /// Its column in `rankings`. Constants only, never user input.
    pub fn column(self) -> &'static str {
        match self {
            Kind::Movie => "movie_id",
            Kind::Series => "series_id",
            Kind::Book => "book_id",
            Kind::BookSeries => "book_series_id",
            Kind::Album => "album_id",
        }
    }
}

pub type Title = (Kind, i64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum Feeling {
    Liked,
    Fine,
    Disliked,
}

impl Feeling {
    /// The best and worst score in it.
    fn scores(self) -> (f64, f64) {
        match self {
            Feeling::Liked => (10.0, 7.0),
            Feeling::Fine => (6.9, 4.0),
            Feeling::Disliked => (3.9, 1.0),
        }
    }
}

/// Which was liked more: the title being ranked, the one it was held against, or neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Preferred {
    This,
    That,
    Neither,
}

/// One answered question.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    /// The ranking it was held against.
    pub than: i64,
    pub prefer: Preferred,
}

/// What the answers so far leave to do.
#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    /// Hold it against the one at `against`; `left` questions at most, this one included.
    Ask { against: usize, left: u32 },
    /// Before the one now at this index, or last.
    Place(usize),
}

/// Where the answers lead among `others`, the rankings with the same feeling, best first. None
/// when they don't fit together or name one that isn't there: the list changed meanwhile.
pub fn next(others: &[i64], answers: &[Answer]) -> Option<Next> {
    let (mut low, mut high) = (0, others.len());
    for answer in answers {
        let at = others.iter().position(|id| *id == answer.than)?;
        match answer.prefer {
            Preferred::This => high = high.min(at),
            Preferred::That => low = low.max(at + 1),
            // As good as it: straight after it, with no more to ask.
            Preferred::Neither if (low..=high).contains(&(at + 1)) => {
                (low, high) = (at + 1, at + 1)
            }
            Preferred::Neither => return None,
        }
        if low > high {
            return None;
        }
    }
    Some(if low == high {
        Next::Place(low)
    } else {
        Next::Ask {
            against: usize::midpoint(low, high),
            left: (high - low).ilog2() + 1,
        }
    })
}

/// The score, to a tenth, of the one at `index` of the `count` with a feeling.
pub fn score(feeling: Feeling, index: usize, count: usize) -> f64 {
    let (best, worst) = feeling.scores();
    let down = if count > 1 {
        index as f64 / (count - 1) as f64
    } else {
        0.0
    };
    ((best - (best - worst) * down) * 10.0).round() / 10.0
}

/// The tier a score falls in.
pub fn tier(score: f64) -> &'static str {
    match score {
        s if s >= 9.0 => "S",
        s if s >= 7.0 => "A",
        s if s >= 5.0 => "B",
        s if s >= 3.5 => "C",
        _ => "D",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Ranking {
    pub id: i64,
    pub feeling: Feeling,
    pub place: i64,
    pub ranked_at: i64,
    movie_id: Option<i64>,
    series_id: Option<i64>,
    book_id: Option<i64>,
    book_series_id: Option<i64>,
    album_id: Option<i64>,
}

impl Ranking {
    /// What it ranks; the table keeps exactly one id.
    pub fn title(&self) -> Title {
        [
            (Kind::Movie, self.movie_id),
            (Kind::Series, self.series_id),
            (Kind::Book, self.book_id),
            (Kind::BookSeries, self.book_series_id),
        ]
        .into_iter()
        .find_map(|(kind, id)| Some((kind, id?)))
        .unwrap_or((Kind::Album, self.album_id.unwrap_or_default()))
    }
}

/// A person's list, best first.
pub async fn ranked(
    db: impl sqlx::SqliteExecutor<'_>,
    me: i64,
    list: List,
) -> sqlx::Result<Vec<Ranking>> {
    sqlx::query_as(
        "SELECT id, feeling, place, ranked_at, movie_id, series_id, book_id, book_series_id,
             album_id
         FROM rankings WHERE user_id = ? AND list = ?
         ORDER BY CASE feeling WHEN 'liked' THEN 1 WHEN 'fine' THEN 2 ELSE 3 END, place",
    )
    .bind(me)
    .bind(list)
    .fetch_all(db)
    .await
}

/// Puts a title at `place` among those with its feeling, moving those from there on along, and
/// away from any place it had. A title ranked again keeps its id.
pub async fn put(
    db: &mut SqliteConnection,
    me: i64,
    (kind, title): Title,
    (list, feeling, place): (List, Feeling, i64),
    now: i64,
) -> sqlx::Result<()> {
    let column = kind.column();
    let had: Option<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "DELETE FROM rankings WHERE user_id = ? AND {column} = ? RETURNING id"
    )))
    .bind(me)
    .bind(title)
    .fetch_optional(&mut *db)
    .await?;
    // In two steps, below zero first, so that no two rows have one place on the way.
    sqlx::query(
        "UPDATE rankings SET place = -(place + 1)
         WHERE user_id = ? AND list = ? AND feeling = ? AND place >= ?",
    )
    .bind(me)
    .bind(list)
    .bind(feeling)
    .bind(place)
    .execute(&mut *db)
    .await?;
    sqlx::query("UPDATE rankings SET place = -place WHERE user_id = ? AND place < 0")
        .bind(me)
        .execute(&mut *db)
        .await?;
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO rankings (id, user_id, list, {column}, feeling, place, ranked_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)"
    )))
    .bind(had)
    .bind(me)
    .bind(list)
    .bind(title)
    .bind(feeling)
    .bind(place)
    .bind(now)
    .execute(&mut *db)
    .await?;
    Ok(())
}

/// Takes a title out of a person's rankings; whether it was there.
pub async fn remove(pool: &SqlitePool, me: i64, (kind, title): Title) -> sqlx::Result<bool> {
    let removed = sqlx::query(sqlx::AssertSqlSafe(format!(
        "DELETE FROM rankings WHERE user_id = ? AND {} = ?",
        kind.column()
    )))
    .bind(me)
    .bind(title)
    .execute(pool)
    .await?;
    Ok(removed.rows_affected() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever the list's length and the place someone has in mind, the questions find it, in
    /// no more than were announced.
    #[test]
    fn the_questions_find_every_place() {
        for count in 0..70_usize {
            let others: Vec<i64> = (0..count as i64).map(|i| i * 3 + 7).collect();
            for wanted in 0..=count {
                let (mut answers, mut most) = (Vec::new(), None);
                let found = loop {
                    match next(&others, &answers).unwrap() {
                        Next::Place(at) => break at,
                        Next::Ask { against, left } => {
                            let most = *most.get_or_insert(left);
                            assert!(answers.len() < most as usize, "{count} {wanted}");
                            assert!(answers.iter().all(|a: &Answer| a.than != others[against]));
                            answers.push(Answer {
                                than: others[against],
                                prefer: if wanted <= against {
                                    Preferred::This
                                } else {
                                    Preferred::That
                                },
                            });
                        }
                    }
                };
                assert_eq!(found, wanted);
            }
        }
        let sixty: Vec<i64> = (0..60).collect();
        assert!(matches!(next(&sixty, &[]), Some(Next::Ask { left: 6, .. })));
    }

    #[test]
    fn a_tie_goes_straight_after_and_answers_that_dont_fit_are_refused() {
        let others = [5, 6, 7, 8];
        let say = |than, prefer| Answer { than, prefer };
        let (this, that, neither) = (Preferred::This, Preferred::That, Preferred::Neither);
        assert_eq!(next(&others, &[say(7, neither)]), Some(Next::Place(3)));
        assert_eq!(next(&others, &[say(9, this)]), None);
        assert_eq!(next(&others, &[say(5, this), say(7, that)]), None);
        assert_eq!(next(&others, &[say(6, this), say(8, neither)]), None);
    }

    #[test]
    fn scores_follow_the_order_and_never_cross_a_feeling() {
        assert!((score(Feeling::Liked, 0, 1) - 10.0).abs() < 1e-9);
        assert!((score(Feeling::Liked, 1, 3) - 8.5).abs() < 1e-9);
        for (better, worse) in [
            (Feeling::Liked, Feeling::Fine),
            (Feeling::Fine, Feeling::Disliked),
        ] {
            assert!(score(better, 8, 9) > score(worse, 0, 9));
        }
        let tiers: Vec<&str> = [10.0, 7.0, 6.9, 4.0, 3.4].map(tier).into();
        assert_eq!(tiers, ["S", "A", "B", "C", "D"]);
    }
}
