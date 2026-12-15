//! A part of a season after the first ("Season 3 Part 2"): files numbered past the season's
//! start come home; files numbered from 01 may be the part's own numbering, so they stay behind.

use super::season_folders::{pack, season_folder};
use super::*;

const PART_TWO: &str =
    "[Judas] Dr Stone (Season 3 pt2.) [1080p][HEVC x265 10bit][Dual-Audio][Multi-Subs] (Batch)";

/// Dr Stone: 24 episodes in season 1, 11 in season 2 and 22 in season 3.
const DR_STONE: (&str, &[i64]) = ("Dr Stone", &[24, 11, 22]);

/// Season 3's part 2, its videos named `name(n)` for each of `numbers`.
fn part_two(
    numbers: std::ops::RangeInclusive<u8>,
    name: fn(u8) -> String,
) -> Vec<(String, Vec<u8>)> {
    numbers
        .map(|n| (format!("{PART_TWO}/{}", name(n)), data(100, n)))
        .collect()
}

#[tokio::test]
async fn a_later_part_numbered_from_01_stays_behind() {
    let r = rig().await;
    let files = part_two(1..=11, |n| format!("[Judas] Dr. Stone - {n:02}.mkv"));
    let id = pack(&r, DR_STONE, (PART_TWO, &files), 3, None).await;
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    let (state, message, ..) = r.state(id).await;
    assert_eq!(state, "failed", "{message:?}");
    assert_eq!(
        message.as_deref(),
        Some(
            "it's part 2 of season 3, and its files are numbered from 01, which may be the \
             part's own numbering as well as the season's: which episodes of season 3 they are \
             can't be told, so none come home"
        )
    );
    assert!(season_folder(&r, "Dr Stone", "Season 03").is_empty());
    // Named with the season, numbered from 01 all the same.
    let r = rig().await;
    let files = part_two(1..=11, |n| format!("[Judas] Dr. Stone - S03E{n:02}.mkv"));
    let id = pack(&r, DR_STONE, (PART_TWO, &files), 3, None).await;
    transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
    assert_eq!(r.state(id).await.0, "failed");
    assert!(season_folder(&r, "Dr Stone", "Season 03").is_empty());
}

#[tokio::test]
async fn a_later_part_numbered_past_the_seasons_start_comes_home() {
    for name in [
        (|n| format!("[Judas] Dr. Stone - S03E{n:02}.mkv")) as fn(u8) -> String,
        // Counted from the series' first episode: 47 to 57 are season 3's 12th to 22nd.
        |n| format!("[Judas] Dr. Stone - {:02}.mkv", n + 35),
    ] {
        let r = rig().await;
        let files = part_two(12..=22, name);
        let id = pack(&r, DR_STONE, (PART_TWO, &files), 3, None).await;
        transfer(&r.pool, &r.seedbox, None, id).await.unwrap();
        let (state, message, ..) = r.state(id).await;
        assert_eq!(state, "imported", "{message:?}");
        let names: Vec<String> = season_folder(&r, "Dr Stone", "Season 03")
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        let expected: Vec<String> = (12..=22).map(name).collect();
        assert_eq!(names, expected);
    }
}
