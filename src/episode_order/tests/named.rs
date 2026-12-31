//! What an order calls its seasons, and which seasons are listed once it's followed.

use super::*;

/// "Some Anime" with story arcs of 30 and 29 episodes and an absolute order, as TMDB gives them.
async fn with_named_groups() -> SqlitePool {
    let pool = some_anime().await;
    let fake = FakeTmdb::default();
    fake.reply(
        "/tv/100/episode_groups",
        vec![Reply::ok(json!({"results": [
            {"id": "arcs", "name": "Story arcs", "type": 5},
            {"id": "all", "name": "Absolute", "type": 2}
        ]}))],
    );
    let group = |id: &str, kind: i64, parts: &[(&str, std::ops::RangeInclusive<i64>)]| {
        let parts: Vec<_> = (0..)
            .zip(parts)
            .map(|(order, (name, ids))| {
                let episodes: Vec<_> = (0..)
                    .zip(ids.clone())
                    .map(|(order, id)| json!({"id": id, "order": order}))
                    .collect();
                json!({"name": name, "order": order, "episodes": episodes})
            })
            .collect();
        Reply::ok(json!({"id": id, "name": id, "type": kind, "groups": parts}))
    };
    fake.reply(
        "/tv/episode_group/arcs",
        vec![group(
            "arcs",
            5,
            &[("Harbour", 1001..=1030), ("The Long Road", 1031..=1059)],
        )],
    );
    fake.reply(
        "/tv/episode_group/all",
        vec![group("all", 2, &[("Absolute", 1001..=1059)])],
    );
    let tmdb = fake.start().await;
    assert!(fetch(&pool, &tmdb, 100).await.unwrap());
    pool
}

async fn called(pool: &SqlitePool) -> Vec<(i64, String)> {
    season_names(pool, 100)
        .await
        .unwrap()
        .into_iter()
        .map(|s| (s.season, s.name))
        .collect()
}

/// The wanted seasons listed: each with whether it's monitored.
async fn listed(pool: &SqlitePool) -> Vec<(i64, bool)> {
    crate::progress::seasons(pool, 1)
        .await
        .unwrap()
        .into_iter()
        .map(|s| (s.season, s.monitored))
        .collect()
}

#[tokio::test]
async fn an_order_by_arcs_has_their_names_and_an_absolute_one_is_every_episode() {
    let pool = with_named_groups().await;
    assert_eq!(called(&pool).await, vec![], "TMDB's own order has numbers");
    let follow = |group: Option<&'static str>, at: i64| {
        let pool = pool.clone();
        async move {
            let done = choose(&pool, 100, group, ChosenBy::Admin, at).await;
            assert_eq!(done.unwrap(), Chosen::Done);
        }
    };
    follow(Some("arcs"), 50).await;
    assert_eq!(
        called(&pool).await,
        vec![(1, "Harbour".into()), (2, "The Long Road".into())]
    );
    let names: Vec<_> = crate::progress::seasons(&pool, 1).await.unwrap();
    assert_eq!(names.last().unwrap().name.as_deref(), Some("The Long Road"));
    // TMDB's one season was monitored, so both arcs are.
    assert_eq!(listed(&pool).await, vec![(0, false), (1, true), (2, true)]);

    follow(Some("all"), 60).await;
    assert_eq!(called(&pool).await, vec![(1, "All episodes".into())]);
    // The second arc isn't left behind as a season that isn't monitored.
    assert_eq!(listed(&pool).await, vec![(0, false), (1, true)]);

    follow(None, 70).await;
    assert_eq!(called(&pool).await, vec![]);
    assert_eq!(listed(&pool).await, vec![(0, false), (1, true)]);
}

#[tokio::test]
async fn names_follow_tmdbs_when_its_group_is_fetched_again() {
    let pool = with_named_groups().await;
    choose(&pool, 100, Some("arcs"), ChosenBy::Admin, 50)
        .await
        .unwrap();
    let fake = FakeTmdb::default();
    fake.reply(
        "/tv/100/episode_groups",
        vec![Reply::ok(json!({"results": [
            {"id": "arcs", "name": "Story arcs", "type": 5}
        ]}))],
    );
    // The same episodes, the first part renamed and the second without a telling name.
    fake.reply(
        "/tv/episode_group/arcs",
        vec![group_reply(
            "arcs",
            &[("Harbour Town", 1001..=1030), ("Season 2", 1031..=1059)],
        )],
    );
    let tmdb = fake.start().await;
    assert!(fetch(&pool, &tmdb, 100).await.unwrap());
    assert_eq!(called(&pool).await, vec![(1, "Harbour Town".into())]);
}
