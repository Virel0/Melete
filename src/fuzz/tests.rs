//! A few thousand inputs for each reader on every change, the same ones each time.

use super::*;

/// Numbers that look random and are the same on every run.
struct Dice(u64);

impl Dice {
    fn under(&mut self, most: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 1).unwrap() % most.max(1)
    }
}

/// What tends to break a reader: ends, limits, and what means something to one of them.
const ODD: [&[u8]; 24] = [
    b"",
    b"\0",
    b"\xff\xfe",
    b"\xef\xbb\xbf",
    b"\r\n",
    b"..",
    b"/",
    b"../",
    b"%2e%2e/",
    b":",
    b"-1",
    b"99999999999999999999999",
    b"9223372036854775807",
    b"NaN",
    b"1e400",
    b"0.5",
    b"[",
    b"]]",
    b"<",
    b"&#x0;",
    b"\"",
    "\u{202e}".as_bytes(),
    "İ".as_bytes(),
    b"e\xcc\x81",
];

/// `seeds` with a few changes: bytes changed, parts cut, said twice, taken from another seed, or
/// put in from [`ODD`].
fn changed(seeds: &[Vec<u8>], dice: &mut Dice) -> Vec<u8> {
    let mut data = seeds[dice.under(seeds.len())].clone();
    for _ in 0..=dice.under(6) {
        let at = dice.under(data.len() + 1);
        let until = at + dice.under((data.len() - at).min(64) + 1);
        match dice.under(6) {
            0 if at < data.len() => data[at] = u8::try_from(dice.under(256)).unwrap(),
            1 => drop(data.drain(at..until)),
            2 => {
                let twice = data[at..until].to_vec();
                data.splice(at..at, twice);
            }
            3 => {
                let other = &seeds[dice.under(seeds.len())];
                let from = dice.under(other.len());
                let some = &other[from..(from + 64).min(other.len())];
                data.splice(at..until, some.iter().copied());
            }
            4 => data.truncate(until),
            _ => drop(data.splice(at..at, ODD[dice.under(ODD.len())].iter().copied())),
        }
    }
    data
}

/// Feeds the reader `name` its seeds and `rounds` changed ones; what broke it is printed.
fn try_out(name: &str, rounds: usize) {
    let (_, reader, seeds) = READERS.iter().find(|(n, ..)| *n == name).unwrap();
    let seeds = seeds();
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    let changes = (0..rounds).map(|_| changed(&seeds, &mut dice));
    for data in seeds.iter().cloned().chain(changes.collect::<Vec<_>>()) {
        let start = std::time::Instant::now();
        let fed = std::panic::catch_unwind(|| reader(&data));
        assert!(fed.is_ok(), "{name} broke on {:?}", text(&data));
        let took = start.elapsed();
        assert!(
            took.as_secs() < 20,
            "{name} took {took:?} on {:?}",
            text(&data)
        );
    }
}

#[test]
fn the_seeds_are_things_that_are_read() {
    let torrents = seeds::torrents();
    assert!(
        torrents
            .iter()
            .all(|t| crate::deluge::torrent_hash(t).is_some())
    );
    let archives = seeds::archives();
    let opened = |data| crate::books::archive::Archive::from_file(unnamed(data).0);
    assert_eq!(opened(&archives[0]).unwrap().names().count(), 3);
    assert_eq!(opened(&archives[1]).unwrap().names().count(), 1);
    let (_file, path) = unnamed(&seeds::books()[0]);
    assert!(crate::books::epub::read(&path).unwrap().cover.is_some());
    let feeds = seeds::feeds();
    assert!(
        !crate::torznab::parse_items(&text(&feeds[0]))
            .unwrap()
            .is_empty()
    );
    assert!(
        !crate::torznab::parse_uindex(&text(&feeds[3]), 1_800_000_000)
            .unwrap()
            .is_empty()
    );
    assert!(
        !crate::torznab::parse_apibay(&text(&feeds[4]))
            .unwrap()
            .is_empty()
    );
    assert!(crate::styled_subtitles::ass::read(&seeds::subtitles()[0]).is_ok());
}

#[test]
fn the_script_runs_every_reader() {
    let script = include_str!("../../tests/fuzz/run.sh");
    let names: Vec<&str> = READERS.iter().map(|(name, ..)| *name).collect();
    assert!(script.contains(&format!("set -- {}\n", names.join(" "))));
}

macro_rules! tried_out {
    ($($test:ident: $name:literal, $rounds:literal;)*) => {
        $(#[test]
        fn $test() {
            try_out($name, $rounds);
        })*

        #[test]
        fn every_reader_is_tried_out() {
            let tried = [$($name),*];
            assert!(READERS.iter().all(|(name, ..)| tried.contains(name)));
        }
    };
}

tried_out! {
    torrents_never_break_it: "torrent", 4000;
    names_never_break_it: "release", 1500;
    feeds_never_break_it: "feed", 150;
    subtitles_never_break_it: "subtitles", 2000;
    lyrics_never_break_it: "lyrics", 4000;
    archives_never_break_it: "archive", 3000;
    books_never_break_it: "book", 2000;
    book_texts_never_break_it: "book-text", 4000;
    nfos_never_break_it: "nfo", 3000;
    playlists_never_break_it: "playlist", 4000;
    proxy_headers_never_break_it: "proxy-header", 4000;
}
