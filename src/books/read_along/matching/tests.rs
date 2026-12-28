use super::*;

/// The lines a narrator would be heard saying of `sentences`: one after the other, a third of a
/// second a word, a moment's pause between; and when each sentence really was read.
fn narrated(sentences: &[String], from: f64) -> (Vec<Line>, Vec<Time>) {
    let mut at = from;
    let mut lines = Vec::new();
    let mut times = Vec::new();
    for sentence in sentences {
        let start = at;
        at += words(sentence).len() as f64 / 3.0;
        lines.push(Line {
            start,
            end: at,
            text: sentence.clone(),
        });
        times.push(Time { start, end: at });
        at += 0.4;
    }
    (lines, times)
}

fn owned(sentences: &[&str]) -> Vec<String> {
    sentences.iter().map(|s| (*s).to_owned()).collect()
}

fn asked(sentences: &[String], lines: &[Line]) -> Option<Vec<Option<Time>>> {
    times(
        &sentences.iter().map(String::as_str).collect::<Vec<_>>(),
        lines,
        &[],
    )
}

const STORY: [&str; 6] = [
    "The lamp had burned since the war, and nobody remembered who lit it.",
    "Odile climbed the stairs twice a day with a can of oil.",
    "“Why?” asked the boy.",
    "She said that a light is a promise, and that ships are bad at reading letters.",
    "He thought about this for most of the winter.",
    "In spring he carried the can himself.",
];

#[test]
fn each_sentence_gets_the_time_its_read_at() {
    let story = owned(&STORY);
    let (lines, truth) = narrated(&story, 12.0);
    let found = asked(&story, &lines).unwrap();
    for (found, truth) in found.iter().zip(&truth) {
        let found = found.unwrap();
        assert!(
            (found.start - truth.start).abs() < 0.01,
            "{found:?} {truth:?}"
        );
        assert!((found.end - truth.end).abs() < 0.01, "{found:?} {truth:?}");
    }
}

#[test]
fn whats_never_read_aloud_has_no_time_and_a_credit_moves_nothing() {
    let mut book = owned(&[
        "Copyright the author, all rights reserved.",
        "First printing.",
    ]);
    book.extend(owned(&STORY));
    book.extend(owned(&[
        "Also by the same author, The Salt Road and other stories.",
    ]));
    let (mut lines, truth) = narrated(&owned(&STORY), 9.0);
    lines.insert(
        0,
        Line {
            start: 1.0,
            end: 8.0,
            text: "This is a recording. The lamp, read by the author.".into(),
        },
    );
    let found = asked(&book, &lines).unwrap();
    assert_eq!((found[0], found[1], found[8]), (None, None, None));
    for (found, truth) in found[2..8].iter().zip(&truth) {
        assert!((found.unwrap().start - truth.start).abs() < 0.01);
    }
}

#[test]
fn a_misheard_sentence_takes_the_time_between_its_neighbours() {
    let story = owned(&STORY);
    let (mut lines, truth) = narrated(&story, 0.0);
    lines[1].text = "Oh deal climb this tears toys a day wither canoe foil.".into();
    lines[2].text = "Y ask the buoy.".into();
    let found = asked(&story, &lines).unwrap();
    for k in 0..6 {
        let (found, truth) = (found[k].unwrap(), truth[k]);
        assert!(
            (found.start - truth.start).abs() < 1.0,
            "{k}: {found:?} {truth:?}"
        );
    }
}

#[test]
fn a_page_left_out_of_the_recording_has_no_time() {
    let story = owned(&STORY);
    let (lines, _) = narrated(&[&story[..2], &story[4..]].concat(), 0.0);
    let found = asked(&story, &lines).unwrap();
    let read: Vec<bool> = found.iter().map(Option::is_some).collect();
    assert_eq!(read, [true, true, false, false, true, true]);
}

#[test]
fn another_books_recording_is_told_apart() {
    let story = owned(&STORY);
    let other = owned(&[
        "It was the custom of the house to dine at eight.",
        "The Colonel disliked fish, and said so to the bishop.",
        "Nobody at the table had ever been to sea, or wished to go.",
    ]);
    assert_eq!(asked(&story, &narrated(&other, 0.0).0), None);
    assert_eq!(asked(&story, &[]), None);
    assert_eq!(asked(&[], &narrated(&other, 0.0).0), None);
}

#[test]
fn a_sentence_starts_where_the_nearest_pause_ends() {
    let story = owned(&STORY);
    let (mut lines, truth) = narrated(&story, 5.0);
    let pauses: Vec<Time> = truth
        .windows(2)
        .map(|t| Time {
            start: t[0].end,
            end: t[1].start,
        })
        .collect();
    // Heard half a second late, and one of them nowhere near a pause.
    for line in &mut lines {
        line.start += 0.5;
        line.end += 0.5;
    }
    lines[3].start += 1.0;
    let found = times(&STORY, &lines, &pauses).unwrap();
    for k in [1, 2, 4, 5] {
        assert_eq!(found[k].unwrap().start, truth[k].start, "{k}");
        assert_eq!(found[k - 1].unwrap().end, truth[k - 1].end, "{k}");
    }
    assert!((found[3].unwrap().start - truth[3].start - 1.5).abs() < 0.01);
}

/// A small seeded generator, so a failure can be run again.
struct Dice(u64);

impl Dice {
    fn next(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % below as u64).unwrap()
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.next(n) == 0
    }

    /// A word of a language with a few hundred common words and thousands of rare ones.
    fn word(&mut self) -> String {
        let rank = if self.one_in(3) {
            self.next(9000)
        } else {
            self.next(60)
        };
        format!("w{rank}")
    }

    fn sentence(&mut self) -> String {
        let words = 1 + self.next(24);
        let said: Vec<String> = (0..words).map(|_| self.word()).collect();
        format!("{}.", said.join(" "))
    }
}

/// Books of a few thousand sentences, read with words misheard, dropped and added, chapters
/// left out and credits put in: every time is in order and inside the recording, nearly every
/// sentence read has one, and nearly all of those are right to about a second.
#[test]
fn long_books_read_imperfectly_are_followed() {
    for seed in 1..=8_u64 {
        let mut dice = Dice(seed * 0x9E37_79B9);
        let book: Vec<String> = (0..2500).map(|_| dice.sentence()).collect();
        let skipped = {
            let from = dice.next(2000);
            from..from + 40 + dice.next(200)
        };
        let read: Vec<usize> = (30..book.len() - 20)
            .filter(|k| !skipped.contains(k))
            .collect();
        let aloud: Vec<String> = read.iter().map(|&k| book[k].clone()).collect();
        let (mut lines, truth) = narrated(&aloud, 20.0);
        for line in &mut lines {
            let mut heard = Vec::new();
            for word in line.text.split(' ') {
                match dice.next(20) {
                    0 => heard.push(dice.word()),
                    1 => {}
                    2 => heard.extend([word.to_owned(), dice.word()]),
                    _ => heard.push(word.to_owned()),
                }
            }
            line.text = heard.join(" ");
        }
        lines.insert(
            0,
            Line {
                start: 0.0,
                end: 18.0,
                text: dice.sentence(),
            },
        );
        let found = asked(&book, &lines).unwrap();
        let mut last = 0.0;
        for time in found.iter().flatten() {
            assert!(
                time.start >= last && time.end >= time.start,
                "seed {seed}: {time:?}"
            );
            last = time.end;
        }
        assert!(last <= truth.last().unwrap().end + 2.0, "seed {seed}");
        let timed = read.iter().filter(|&&k| found[k].is_some()).count();
        assert!(
            timed * 100 >= read.len() * 98,
            "seed {seed}: {timed} of {}",
            read.len()
        );
        let right = read
            .iter()
            .zip(&truth)
            .filter(|&(&k, truth)| found[k].is_some_and(|t| (t.start - truth.start).abs() < 1.2))
            .count();
        assert!(
            right * 100 >= read.len() * 97,
            "seed {seed}: {right} of {}",
            read.len()
        );
        let unread = (0..30)
            .chain(skipped)
            .chain(book.len() - 20..book.len())
            .filter(|&k| found[k].is_some())
            .count();
        assert!(
            unread <= 5,
            "seed {seed}: {unread} unread sentences given a time"
        );
    }
}
