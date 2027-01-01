//! Books and comics as files: what their paths say about them, and what EPUBs, CBZs and folders
//! of images say about themselves, read safely. Every file here may be hostile (a zip bomb,
//! paths that climb out of the archive, XML nested without end), so archives are read with caps
//! on their entries and sizes, never unpacked to disk, and XML with a cap on how deep it nests.
//! Nothing is ever written to a library.

pub mod archive;
pub mod blocks;
pub mod colour;
pub mod comicinfo;
pub mod contents;
pub mod epub;
pub mod naming;
pub mod panels;
pub mod pdf;
#[cfg_attr(
    not(feature = "local-ai"),
    allow(dead_code, reason = "audiobooks are heard only by the local AI")
)]
pub mod read_along;
pub mod series;
pub mod shown;
pub mod unpacked;
pub mod uploads;
pub mod xml;

/// Who someone is to a book, as stored in `book_credits.role`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Role {
    Author,
    Illustrator,
    Translator,
    Editor,
    Narrator,
    Colorist,
    Letterer,
    Cover,
}

impl Role {
    /// The role as stored.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Author => "author",
            Self::Illustrator => "illustrator",
            Self::Translator => "translator",
            Self::Editor => "editor",
            Self::Narrator => "narrator",
            Self::Colorist => "colorist",
            Self::Letterer => "letterer",
            Self::Cover => "cover",
        }
    }

    /// The role a MARC relator code names (`aut`, `ill`, `trl`…), for the ones kept.
    pub fn from_marc(code: &str) -> Option<Self> {
        Some(match code.trim().to_ascii_lowercase().as_str() {
            "aut" | "cre" | "wam" => Self::Author,
            "ill" | "art" | "drm" => Self::Illustrator,
            "trl" => Self::Translator,
            "edt" => Self::Editor,
            "nrt" | "spk" => Self::Narrator,
            "clr" => Self::Colorist,
            "ltr" => Self::Letterer,
            "cov" => Self::Cover,
            _ => return None,
        })
    }
}

/// Which way pages turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    LeftToRight,
    RightToLeft,
}

impl Direction {
    /// As stored and as Readium names it: `ltr` or `rtl`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LeftToRight => "ltr",
            Self::RightToLeft => "rtl",
        }
    }
}
