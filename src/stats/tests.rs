use super::*;

const MINUTE: i64 = 60_000;
/// 2027-03-28 00:30 UTC, a Sunday: half an hour before clocks go forward in much of Europe.
const BEFORE: i64 = 1_806_193_800;

#[test]
fn a_clock_change_moves_what_comes_after_it() {
    let clock = Clock::parse(60, Some(&format!("{}:120", BEFORE + 1800))).unwrap();
    let mut times = Times::default();
    times.add(&clock, BEFORE * 1000, 10 * MINUTE);
    times.add(&clock, (BEFORE + 3600) * 1000, 5 * MINUTE);
    let sunday = times.week()[6];
    // 00:30 UTC is 01:30 on the clock; an hour later it's 03:30.
    assert_eq!((sunday[1], sunday[2], sunday[3]), (10, 0, 5));
    assert_eq!(times.minutes(), 15);
}

#[test]
fn a_clock_that_makes_no_sense_is_refused() {
    assert!(Clock::parse(0, None).is_some());
    for (offset, changes) in [
        (841, None),
        (0, Some("")),
        (0, Some("5")),
        (0, Some("5:x")),
        (0, Some("5:900")),
        (0, Some("5:60,5:0")),
        (0, Some("9:60,5:0")),
    ] {
        assert_eq!(Clock::parse(offset, changes), None, "{offset} {changes:?}");
    }
    let many = |n: i64| {
        (0..n)
            .map(|i| format!("{i}:0"))
            .collect::<Vec<_>>()
            .join(",")
    };
    assert!(Clock::parse(0, Some(&many(200))).is_some());
    assert!(Clock::parse(0, Some(&many(201))).is_none());
}

#[test]
fn days_and_months_follow_the_clock_and_small_times_add_up() {
    // 2026-12-31 23:30 UTC is already the new year at UTC+1.
    let eve = 1_798_759_800_000;
    let mut times = Times::default();
    let clock = Clock::parse(60, None).unwrap();
    times.add(&clock, eve, MINUTE / 2);
    times.add(&clock, eve + 1000, MINUTE / 2);
    times.add(&clock, eve - 86_400_000, MINUTE);
    times.add(&clock, eve, -MINUTE);
    let day = |date: &str| Day {
        date: date.into(),
        minutes: 1,
    };
    assert_eq!(times.days(), [day("2026-12-31"), day("2027-01-01")]);
    assert_eq!(times.busiest(), Some(day("2027-01-01")));
    let months: Vec<String> = times.months().into_iter().map(|m| m.month).collect();
    assert_eq!(months, ["2026-12", "2027-01"]);
    assert_eq!(Times::default().busiest(), None);
}

#[test]
fn the_most_time_comes_first_and_a_tie_goes_by_name() {
    let mut named = Named::default();
    for (name, ms) in [
        ("Drama", 60_000),
        ("Comedy", 60_000),
        ("Crime", 90_000),
        ("None", 0),
    ] {
        named.add(name, ms);
    }
    named.add("Drama", 0);
    let names: Vec<String> = named.top(2).into_iter().map(|s| s.name).collect();
    assert_eq!(names, ["Crime", "Comedy"]);
}
