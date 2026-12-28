//! A book, its recording, and a stand-in for speech to text that hears it: each sentence is a
//! tone whose pitch says which one it is, as long as its words take, with a pause after it.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use sqlx::SqlitePool;

use super::*;
use crate::local_ai::subtitles::{CHUNK, Cue, Joined, RATE};

/// The book: two chapters of what's read aloud, by paragraph.
pub const CHAPTERS: [&[&[&str]]; 2] = [
    &[
        &[
            "The lamp had burned since the war, and nobody remembered who lit it.",
            "Odile climbed the stairs twice a day with a can of oil.",
        ],
        &["“Why?” asked the boy."],
    ],
    &[
        &["She said that a light is a promise, and that ships are bad at reading letters."],
        &[
            "He thought about this for most of the winter.",
            "In spring he carried the can himself.",
        ],
    ],
];

pub fn spoken() -> Vec<&'static str> {
    CHAPTERS
        .iter()
        .flat_map(|c| c.iter())
        .flat_map(|p| p.iter())
        .copied()
        .collect()
}

/// How long sentence `k` takes to read: 0.3 seconds a word.
pub fn length(k: usize) -> f64 {
    spoken()[k].split_whitespace().count() as f64 * 0.3
}

/// Seconds of quiet before each sentence.
pub const PAUSE: f64 = 0.6;

/// A recording of the sentences `which`, and when each starts in it.
fn recording(which: &[usize]) -> (Vec<f32>, Vec<f64>) {
    let (mut samples, mut starts) = (Vec::new(), Vec::new());
    for &k in which {
        samples.resize(samples.len() + (PAUSE * RATE as f64) as usize, 0.0);
        starts.push(samples.len() as f64 / RATE as f64);
        let pitch = 300.0 + 100.0 * k as f64;
        samples.extend((0..(length(k) * RATE as f64) as usize).map(|i| {
            (0.5 * (i as f64 / RATE as f64 * pitch * std::f64::consts::TAU).sin()) as f32
        }));
    }
    samples.resize(samples.len() + RATE, 0.0);
    (samples, starts)
}

/// Writes `samples` as a WAV file.
fn wav(path: &Path, samples: &[f32]) {
    let data: Vec<u8> = samples
        .iter()
        .flat_map(|s| ((s * 32767.0) as i16).to_le_bytes())
        .collect();
    let (rate, size) = (RATE as u32, data.len() as u32);
    let mut out = b"RIFF".to_vec();
    out.extend((36 + size).to_le_bytes());
    out.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    out.extend(rate.to_le_bytes());
    out.extend((rate * 2).to_le_bytes());
    out.extend(b"\x02\0\x10\0data");
    out.extend(size.to_le_bytes());
    out.extend(data);
    std::fs::write(path, out).unwrap();
}

/// Reads the pitches back: how many times it was given audio is counted.
#[derive(Default)]
pub struct Tones {
    pub blocks: AtomicUsize,
}

impl Listener for Tones {
    fn speech(&self, samples: &[f32]) -> anyhow::Result<Vec<f32>> {
        self.blocks.fetch_add(1, Ordering::SeqCst);
        Ok(samples
            .chunks(CHUNK)
            .map(|c| {
                if c.iter().any(|s| s.abs() > 0.05) {
                    0.9
                } else {
                    0.0
                }
            })
            .collect())
    }

    fn languages(&self) -> Vec<&'static str> {
        vec!["en", "fr"]
    }

    fn language(&self, _: &[f32]) -> anyhow::Result<usize> {
        Ok(0)
    }

    fn cues(&self, joined: &Joined, _: usize) -> anyhow::Result<Vec<Cue>> {
        let (mut cues, mut from) = (Vec::new(), None);
        for (at, chunk) in joined
            .samples
            .chunks(CHUNK)
            .chain([&[0.0_f32][..]])
            .enumerate()
        {
            let loud = chunk.iter().any(|s| s.abs() > 0.05);
            match from {
                None if loud => from = Some(at * CHUNK),
                Some(start) if !loud => {
                    let tone = &joined.samples[start..(at * CHUNK).min(joined.samples.len())];
                    let turns = tone
                        .windows(2)
                        .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
                        .count();
                    let pitch = turns as f64 / (tone.len() as f64 / RATE as f64);
                    let k = ((pitch - 300.0) / 100.0).round().max(0.0) as usize;
                    let seconds = |s: usize| s as f32 / RATE as f32;
                    let (start, end) = joined.placed(seconds(start), seconds(start + tone.len()));
                    // Late by a little, as speech to text is.
                    cues.extend(Cue::new(start + 0.2, end + 0.2, spoken()[k]));
                    from = None;
                }
                _ => {}
            }
        }
        Ok(cues)
    }
}

/// A library at `root` holding the book (edition 1) and its recording (edition 2) in two parts,
/// one for each chapter, with this on. When each sentence starts in its part.
pub async fn shelf(root: &Path) -> (SqlitePool, Vec<f64>) {
    let text = |chapter: usize| {
        let paragraphs: String = CHAPTERS[chapter]
            .iter()
            .map(|p| format!("<p>{}</p>", p.join(" ")))
            .collect();
        format!(
            r#"<html xmlns="http://www.w3.org/1999/xhtml"><body><h1>Part {chapter}</h1>{paragraphs}</body></html>"#
        )
    };
    let (one, two) = (text(0), text(1));
    crate::books::archive::testing::zip(
        &root.join("lamp.epub"),
        &[
            ("META-INF/container.xml", br#"<container><rootfiles><rootfile full-path="b.opf"/></rootfiles></container>"#),
            ("b.opf", br#"<package version="3.0"><metadata/><manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/><item id="b" href="b.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="a"/><itemref idref="b"/></spine></package>"#),
            ("a.xhtml", one.as_bytes()),
            ("b.xhtml", two.as_bytes()),
        ],
    );
    std::fs::create_dir_all(root.join("lamp")).unwrap();
    let (first, mut starts) = recording(&[0, 1, 2]);
    let (second, more) = recording(&[3, 4, 5]);
    starts.extend(more);
    wav(&root.join("lamp/1.wav"), &first);
    wav(&root.join("lamp/2.wav"), &second);
    let seconds = |s: &[f32]| s.len() as f64 / RATE as f64;
    let pool = crate::db::open_in_memory().await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        r#"INSERT INTO libraries (id, name, kind, path) VALUES
             (1, 'books', 'books', '{root}'), (2, 'audio', 'audiobooks', '{root}');
         INSERT INTO book_works (id, key, title) VALUES (1, 'lamp', 'The Lamp');
         INSERT INTO book_editions (id, library_id, rel_path, format, size, modified_at,
             first_seen_generation, seen_generation, read_version, work_id, title) VALUES
             (1, 1, 'lamp.epub', 'epub', 5, 1, 1, 1, 1, 1, 'The Lamp'),
             (2, 2, 'lamp', 'audio', 9, 1, 1, 1, 1, 1, 'The Lamp');
         INSERT INTO book_chapters (edition_id, number, title, parts, words, images) VALUES
             (1, 0, 'One', '["a.xhtml"]', 30, 0), (1, 1, 'Two', '["b.xhtml"]', 30, 0);
         INSERT INTO book_audio_parts (edition_id, number, name, size, duration_seconds) VALUES
             (2, 0, '1.wav', 1, {}), (2, 1, '2.wav', 1, {});
         INSERT INTO settings (name, value, updated_at) VALUES ('MELETE_LOCAL_AI', 'on', 0),
             ('MELETE_LOCAL_AI_READ_ALONG', 'small', 0);"#,
        seconds(&first),
        seconds(&second),
        root = root.display(),
    )))
    .execute(&pool)
    .await
    .unwrap();
    (pool, starts)
}

/// Hears and matches everything due with `tones`: how many pairs were matched.
pub async fn run(pool: &SqlitePool, tones: &Arc<Tones>) -> usize {
    let tones = tones.clone();
    make_all(pool, Path::new("ffmpeg"), move |_, _| Ok(tones), || false)
        .await
        .unwrap()
}
