use super::super::tests::{setup, want_frieren_listed};
use super::*;

fn item(imdb: Option<&str>, tvdb: Option<i64>, tmdb: Option<i64>) -> torznab::Item {
    torznab::Item {
        imdb_id: imdb.map(str::to_owned),
        tvdb_id: tvdb,
        tmdb_id: tmdb,
        ..torznab::Item::default()
    }
}

fn dune() -> Wanted {
    Wanted {
        tmdb_id: Some(693134),
        imdb_id: Some("tt15239678".into()),
        ..Wanted::default()
    }
}

/// Two films of one name and year are told apart by the ids the indexer gives alone.
#[test]
fn an_indexers_ids_say_another_title_unless_one_is_the_titles_own() {
    let other = item(Some("0099999"), None, None);
    assert_eq!(
        other_title(&other, &dune()).as_deref(),
        Some("the indexer says it's IMDb tt99999, not 15239678")
    );
    let mixed = item(Some("99999"), None, Some(693134));
    assert_eq!(other_title(&mixed, &dune()), None);
    let unknown = item(None, Some(5), None);
    assert_eq!(other_title(&unknown, &dune()), None);
}

/// Decides on `name`, which the indexer says is `tvdb`, for Frieren's season 1 or an episode of
/// it, airing `days` from now: whether it's taken, and why not.
async fn decided(
    episode: Option<i64>,
    (name, tvdb): (&str, Option<i64>),
    days: i64,
) -> (bool, Vec<String>) {
    let pool = setup().await;
    let id = want_frieren_listed(&pool, None).await;
    sqlx::query("UPDATE tmdb_episodes SET air_date = date('now', ? || ' days') WHERE season = 1")
        .bind(format!("{days:+}"))
        .execute(&pool)
        .await
        .unwrap();
    let target = Target::Series {
        id,
        season: 1,
        episode,
    };
    let wanted = load_wanted(&pool, target).await.unwrap().unwrap();
    let profile = profile_for(&pool, target, &wanted).await.unwrap();
    let profile = profile.unwrap_or_else(|why| panic!("{why}"));
    let found = torznab::Item {
        title: name.into(),
        tvdb_id: tvdb,
        ..torznab::Item::default()
    };
    let decided = decide_all(&pool, None, &wanted, &profile, target, &[(1, &found)], true)
        .await
        .unwrap();
    let decision = &decided[0].2;
    (decision.accepted, decision.rejections.clone())
}

const EPISODE: &str = "Frieren.Beyond.Journeys.End.S01E05.1080p.WEB-DL.H.264-GRP";
const SEASON: &str = "Frieren.Beyond.Journeys.End.S01.1080p.WEB-DL.H.264-GRP";

#[tokio::test]
async fn a_release_long_before_it_airs_is_most_likely_a_fake() {
    for (episode, name) in [(Some(5), EPISODE), (None, SEASON)] {
        let (accepted, why) = decided(episode, (name, None), 10).await;
        assert!(
            !accepted && why[0].contains("most likely a fake"),
            "{why:?}"
        );
        for days in [2, -30] {
            let (accepted, why) = decided(episode, (name, None), days).await;
            assert!(accepted, "{name} {days}: {why:?}");
        }
    }
}

/// With no pack found, a season search takes episodes turned down for nothing but being single.
#[tokio::test]
async fn another_shows_episode_isnt_only_a_single_episode() {
    let (_, own) = decided(None, (EPISODE, Some(424536)), -30).await;
    assert_eq!(own.len(), 1, "{own:?}");
    let (_, other) = decided(None, (EPISODE, Some(5)), -30).await;
    assert_eq!(other.len(), 2, "{other:?}");
}
