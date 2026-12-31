//! What a video shows on a player without Dolby Vision.

use super::VideoStream;

/// What a video shows on a player that doesn't do Dolby Vision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picture {
    Sdr,
    Hdr10,
    Hlg,
    /// Dolby Vision with no other picture to fall back to, or one not known.
    DolbyVisionOnly,
}

impl VideoStream {
    /// What this stream shows on a player that doesn't do Dolby Vision.
    pub fn picture(&self) -> Picture {
        match self.hdr.as_deref() {
            None => Picture::Sdr,
            Some("HDR10") => Picture::Hdr10,
            Some("HLG") => Picture::Hlg,
            _ => match self
                .dolby_vision
                .as_ref()
                .and_then(|d| d.fallback.as_deref())
            {
                Some("hdr10") => Picture::Hdr10,
                Some("hlg") => Picture::Hlg,
                Some("sdr") => Picture::Sdr,
                _ => Picture::DolbyVisionOnly,
            },
        }
    }
}
