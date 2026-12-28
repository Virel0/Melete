//! The admins' rules for book, audiobook and comic releases: the formats each kind takes,
//! best first, and whether a manga wanted in colour may be taken in black and white when no
//! coloured release is found. Kept in one row; until an admin saves them, the defaults hold.

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

/// The rules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    /// Ebook formats, best first.
    pub books: Vec<String>,
    /// Audiobook formats, best first.
    pub audiobooks: Vec<String>,
    /// Comic formats, best first.
    pub comics: Vec<String>,
    /// Whether a manga wanted in colour may be taken in black and white when no coloured
    /// release is found. It then ranks below every coloured one.
    pub colour_fallback: bool,
}

/// The formats each ranking may list. MOBI and AZW3 are in none: they're never taken.
pub const RANKABLE: [(&str, &[&str]); 3] = [
    ("books", &["EPUB", "PDF"]),
    ("audiobooks", &["M4B", "MP3", "M4A", "FLAC"]),
    ("comics", &["CBZ", "CBR", "CB7", "PDF"]),
];

impl Default for Rules {
    fn default() -> Self {
        let own = |list: &[&str]| list.iter().map(|f| (*f).to_owned()).collect();
        Rules {
            books: own(&["EPUB", "PDF"]),
            audiobooks: own(&["M4B", "MP3"]),
            comics: own(&["CBZ", "CBR", "PDF"]),
            colour_fallback: false,
        }
    }
}

impl Rules {
    /// Why these rules can't be kept, if they can't: a ranking lists a format its kind can't
    /// have (MOBI and AZW3 never), the same one twice, or none.
    pub fn problem(&self) -> Option<String> {
        let lists = [
            (RANKABLE[0], &self.books),
            (RANKABLE[1], &self.audiobooks),
            (RANKABLE[2], &self.comics),
        ];
        for ((kind, allowed), list) in lists {
            if list.is_empty() {
                return Some(format!("{kind} ranks one format at least"));
            }
            for (i, format) in list.iter().enumerate() {
                if !allowed.contains(&format.as_str()) {
                    return Some(format!("{kind} ranks only {}", allowed.join(", ")));
                }
                if list[..i].contains(format) {
                    return Some(format!("{kind} ranks {format} twice"));
                }
            }
        }
        None
    }

    /// The ranking for a book, audiobook or comic.
    pub(super) fn ranking(&self, kind: &str) -> &[String] {
        match kind {
            "book" => &self.books,
            "audiobook" => &self.audiobooks,
            _ => &self.comics,
        }
    }

    /// `format`'s place in the ranking for a `kind`, in any case: higher is better, 0 for one
    /// it doesn't list.
    pub(crate) fn place(&self, kind: &str, format: &str) -> i64 {
        let ranking = self.ranking(kind);
        ranking
            .iter()
            .position(|f| f.eq_ignore_ascii_case(format))
            .map_or(0, |i| (ranking.len() - i) as i64)
    }
}

/// The rules in force: the saved ones, or the defaults when none were saved.
pub async fn rules(pool: &SqlitePool) -> anyhow::Result<Rules> {
    let saved: Option<String> =
        sqlx::query_scalar("SELECT rules FROM book_release_rules WHERE id = 1")
            .fetch_optional(pool)
            .await?;
    Ok(match saved {
        Some(json) => serde_json::from_str(&json)?,
        None => Rules::default(),
    })
}

/// Saves `rules`, which must have no [`Rules::problem`].
pub async fn save(pool: &SqlitePool, rules: &Rules, now: i64) -> anyhow::Result<()> {
    anyhow::ensure!(rules.problem().is_none(), "rules with a problem");
    sqlx::query(
        "INSERT INTO book_release_rules (id, rules, updated_at) VALUES (1, ?, ?)
         ON CONFLICT (id) DO UPDATE SET rules = excluded.rules, updated_at = excluded.updated_at",
    )
    .bind(serde_json::to_string(rules)?)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(())
}
