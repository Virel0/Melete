use super::*;
use crate::db;

const QUARTER: i64 = 15 * 60;

/// A sync `quarters` quarters of an hour in, where each indexer (its id and name) answered or
/// failed.
async fn sync(pool: &SqlitePool, quarters: i64, asked: &[(i64, &str, bool)]) -> Changes {
    let asked: Vec<IndexerOutcome> = asked
        .iter()
        .map(|&(indexer_id, name, answered)| IndexerOutcome {
            indexer_id,
            name: name.into(),
            results: 0,
            error: (!answered).then(|| "the page isn't what Melete expects".into()),
        })
        .collect();
    let asked: Vec<&IndexerOutcome> = asked.iter().collect();
    start_record(pool, quarters * QUARTER, &asked, 0)
        .await
        .unwrap();
    changes(pool).await.unwrap()
}

fn failing(name: &str) -> Changes {
    Changes {
        failing: vec![name.into()],
        back: vec![],
    }
}

fn back(name: &str) -> Changes {
    Changes {
        failing: vec![],
        back: vec![name.into()],
    }
}

#[tokio::test]
async fn an_indexer_failing_for_three_hours_is_said_once_and_so_is_its_return() {
    let pool = db::open_in_memory().await;
    assert_eq!(changes(&pool).await.unwrap(), Changes::default());
    let none = Changes::default();
    let both = |answers| [(1, "Uindex", answers), (2, "Nyaa", true)];
    assert_eq!(sync(&pool, 0, &both(true)).await, none);
    // From the 1st quarter to the 12th is 2 h 45 min; the 13th makes it three hours.
    for quarter in 1..=12 {
        assert_eq!(sync(&pool, quarter, &both(false)).await, none, "{quarter}");
    }
    assert_eq!(sync(&pool, 13, &both(false)).await, failing("Uindex"));
    for quarter in 14..=40 {
        assert_eq!(sync(&pool, quarter, &both(false)).await, none, "{quarter}");
    }
    assert_eq!(sync(&pool, 41, &both(true)).await, back("Uindex"));
    assert_eq!(sync(&pool, 42, &both(true)).await, none);
}

#[tokio::test]
async fn a_short_outage_is_never_said() {
    let pool = db::open_in_memory().await;
    let none = Changes::default();
    // Three hours of failing with one answer in the middle.
    for quarter in 0..=20 {
        let answers = quarter == 10;
        let changed = sync(&pool, quarter, &[(1, "Uindex", answers)]).await;
        assert_eq!(changed, none, "{quarter}");
    }
}

#[tokio::test]
async fn a_server_that_was_off_hasnt_seen_it_fail() {
    let pool = db::open_in_memory().await;
    let none = Changes::default();
    assert_eq!(sync(&pool, 0, &[(1, "Uindex", false)]).await, none);
    // Days later, the connection not up yet.
    for quarter in 400..=401 {
        let changed = sync(&pool, quarter, &[(1, "Uindex", false)]).await;
        assert_eq!(changed, none, "{quarter}");
    }
    assert_eq!(sync(&pool, 402, &[(1, "Uindex", true)]).await, none);
}

#[tokio::test]
async fn one_turned_off_starts_over_and_several_are_said_together() {
    let pool = db::open_in_memory().await;
    let none = Changes::default();
    let two = [(1, "Uindex", false), (2, "Nyaa", false)];
    for quarter in 0..=11 {
        assert_eq!(sync(&pool, quarter, &two).await, none, "{quarter}");
    }
    let both = Changes {
        failing: vec!["Uindex".into(), "Nyaa".into()],
        back: vec![],
    };
    assert_eq!(sync(&pool, 12, &two).await, both);
    // Off for one sync: nothing's said of it then, nor when it's back on and answers.
    assert_eq!(sync(&pool, 13, &two[1..]).await, none);
    assert_eq!(sync(&pool, 14, &[(1, "Uindex", true), two[1]]).await, none);
}

#[tokio::test]
async fn one_with_nothing_wanted_or_failing_in_part_hasnt_stopped_answering() {
    let pool = db::open_in_memory().await;
    let asked = |name: &str, results, error: &str| IndexerOutcome {
        indexer_id: name.len() as i64,
        name: name.into(),
        results,
        error: Some(error.into()),
    };
    for quarter in 0..=20 {
        let music = asked("Music", 0, "it has no movie or TV categories");
        let partly = asked("Partly", 40, "the indexer answered 503");
        start_record(&pool, quarter * QUARTER, &[&music, &partly], 0)
            .await
            .unwrap();
        assert_eq!(
            changes(&pool).await.unwrap(),
            Changes::default(),
            "{quarter}"
        );
    }
}
