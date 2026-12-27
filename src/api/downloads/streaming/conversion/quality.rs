//! A server ceiling and a separate per-play choice. Old clients keep 360p.
use super::{ApiError, missing};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Quality {
    Low,
    Hd,
    Full,
}

impl Quality {
    pub(super) fn ceiling() -> Self {
        Self::configured(
            std::env::var("MELETE_PIERIA_PREVIEW_HEIGHT")
                .ok()
                .as_deref(),
        )
    }

    fn configured(value: Option<&str>) -> Self {
        value.and_then(Self::parse).unwrap_or(Self::Low)
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "360" => Some(Self::Low),
            "720" => Some(Self::Hd),
            "1080" => Some(Self::Full),
            _ => None,
        }
    }

    pub(super) fn height(self) -> u32 {
        match self {
            Self::Low => 360,
            Self::Hd => 720,
            Self::Full => 1080,
        }
    }

    pub(super) fn suffix(self) -> &'static str {
        match self {
            Self::Low => "",
            Self::Hd => "&height=720",
            Self::Full => "&height=1080",
        }
    }

    /// Fit both dimensions, rounding to even chroma boundaries. Never enlarge.
    pub(super) fn size(self, w: u32, h: u32) -> Option<[u32; 2]> {
        if !(16..=3840).contains(&w)
            || !(16..=2160).contains(&h)
            || !w.is_multiple_of(2)
            || !h.is_multiple_of(2)
        {
            return None;
        }
        let max_h = self.height();
        let max_w = max_h * 16 / 9;
        let nearest = |n: u32, d: u32| ((n + d) / (2 * d)) * 2;
        let [width, height] = if w <= max_w && h <= max_h {
            [w, h]
        } else if w * max_h > h * max_w {
            [max_w, nearest(h * max_w, w)]
        } else {
            [nearest(w * max_h, h), max_h]
        };
        (width >= 16 && height >= 16).then_some([width, height])
    }
}

/// A malformed conversion request must never become a full direct download.
pub(super) fn query(raw: &str, ceiling: Quality) -> Result<Option<(&str, Quality)>, ApiError> {
    let key = |s: &str| matches!(s.split('=').next(), Some("convert" | "height"));
    if !raw.split('&').any(key) {
        return Ok(None);
    }
    let (mut part, mut height) = (None, None);
    for field in raw.split('&') {
        match field.split_once('=') {
            Some(("convert", value)) if part.is_none() => part = Some(value),
            Some(("height", value)) if height.is_none() => {
                height = Some(
                    Quality::parse(value)
                        .filter(|&h| h <= ceiling)
                        .ok_or_else(missing)?,
                );
            }
            _ => return Err(missing()),
        }
    }
    Ok(Some((
        part.ok_or_else(missing)?,
        height.unwrap_or(Quality::Low),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use Quality::*;

    #[test]
    fn quality_cannot_exceed_the_host_limit() {
        for invalid in [None, Some(""), Some("4k"), Some("1080 "), Some("1280")] {
            assert_eq!(Quality::configured(invalid), Low);
        }
        for limit in [Low, Hd, Full] {
            assert!(matches!(query("other=1", limit), Ok(None)));
            assert_eq!(
                query("convert=main", limit).ok().flatten(),
                Some(("main", Low))
            );
            for choice in [Low, Hd, Full] {
                for raw in [
                    format!("convert=7{}", choice.suffix()),
                    format!("height={}&convert=7", choice.height()),
                ] {
                    if choice <= limit {
                        assert_eq!(query(&raw, limit).ok().flatten(), Some(("7", choice)));
                    } else {
                        assert!(query(&raw, limit).is_err());
                    }
                }
            }
        }
        for bad in [
            "height=720",
            "convert",
            "convert=main&height=0720",
            "height=4k&convert=2",
            "convert=main&height=360&height=1080",
            "convert=0&convert=1",
            "convert=2&other=1",
        ] {
            assert!(query(bad, Full).is_err());
        }
    }

    #[test]
    fn fits_without_upscaling_or_extreme_aspect_ratios() {
        assert_eq!(Low.size(1920, 1080), Some([640, 360]));
        assert_eq!(Hd.size(1920, 1080), Some([1280, 720]));
        assert_eq!(Full.size(3840, 2160), Some([1920, 1080]));
        assert_eq!(Hd.size(1080, 1920), Some([406, 720]));
        assert_eq!(Hd.size(3840, 1600), Some([1280, 534]));
        assert_eq!(Full.size(320, 240), Some([320, 240]));
        assert_eq!(Hd.size(3840, 16), None);
        assert_eq!(Hd.size(640, 479), None);
        assert_eq!(Hd.size(u32::MAX, 2160), None);
    }
}
