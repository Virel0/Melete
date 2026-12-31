//! Require agreement between the selected picture, fresh probe and map.
//! Dual-layer delivery requires a separate Profile 7 copy plan.
use crate::probe::VideoStream;
use crate::transcode::VisionFallback;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Signal {
    profile: u8,
    compatibility: u8,
    mode: Option<VisionFallback>,
}

pub(super) fn signal(
    video: &VideoStream,
    stored: &VideoStream,
    dual_layer: bool,
) -> Option<Signal> {
    if video.codec != "hevc"
        || video.hdr.as_deref() != Some("Dolby Vision")
        || video.dolby_vision != stored.dolby_vision
    {
        return None;
    }
    let record = video.dolby_vision.as_ref()?;
    if dual_layer != (record.profile? == 7) {
        return None;
    }
    let (profile, compatibility) = match (record.profile?, record.fallback.as_deref()) {
        (5, None) => (5, 0),
        (7, Some("hdr10")) => (7, 6),
        (8, Some("hdr10")) => (8, 1),
        (8, Some("hlg")) => (8, 4),
        _ => return None,
    };
    Some(Signal {
        profile,
        compatibility,
        mode: None,
    })
}

pub(super) fn fallback(
    video: &VideoStream,
    stored: &VideoStream,
    mode: VisionFallback,
) -> Option<Signal> {
    let dual = video.dolby_vision.as_ref()?.profile? == 7;
    let src = signal(video, stored, dual)?;
    match (src.profile, mode) {
        (7, VisionFallback::Profile81 | VisionFallback::Base) | (8, VisionFallback::Base) => {
            Some(Signal {
                profile: 8,
                compatibility: if dual { 1 } else { src.compatibility },
                mode: Some(mode),
            })
        }
        _ => None,
    }
}

// Pieria writes explicit short lengths, the video track first and
// one visual sample entry. Never search opaque bytes for a marker.
pub(super) fn child<'a>(mut boxes: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    loop {
        let current = boxes.get(4..8)?.try_into().ok()?;
        let body = super::take_box(&mut boxes, current)?;
        if current == kind {
            return Some(body);
        }
    }
}

fn description(mut data: &[u8]) -> Option<&[u8]> {
    for kind in [b"moov", b"trak", b"mdia", b"minf", b"stbl", b"stsd"] {
        data = child(data, kind)?;
    }
    let mut entries = data.strip_prefix(&[0, 0, 0, 0, 0, 0, 0, 1])?;
    let kind: &[u8; 4] = entries.get(4..8)?.try_into().ok()?;
    if !matches!(kind, b"dvh1" | b"hvc1") {
        return None;
    }
    let description = super::take_box(&mut entries, kind)?.get(78..)?;
    entries.is_empty().then_some(description)
}

/// Whether the map lists the headers a decoder needs: the video, sequence and picture parameter
/// sets. A map without them plays as a black picture or not at all.
pub(super) fn has_headers(map: &[u8]) -> bool {
    let kinds = description(map)
        .and_then(|d| child(d, b"hvcC"))
        .and_then(header_kinds);
    kinds.is_some_and(|kinds| [32, 33, 34].iter().all(|k| kinds.contains(k)))
}

/// The kinds of header an `hvcC` record holds at least one of.
fn header_kinds(record: &[u8]) -> Option<Vec<u8>> {
    let (&arrays, mut rest) = record.get(22..)?.split_first()?;
    let mut kinds = Vec::new();
    for _ in 0..arrays {
        let (&[kind, a, b], tail) = rest.split_first_chunk()?;
        rest = tail;
        for _ in 0..u16::from_be_bytes([a, b]) {
            let (&length, tail) = rest.split_first_chunk()?;
            let (header, tail) = tail.split_at_checked(u16::from_be_bytes(length).into())?;
            rest = tail;
            if !header.is_empty() {
                kinds.push(kind & 0x3f);
            }
        }
    }
    Some(kinds)
}

impl Signal {
    pub(super) fn flag(self) -> &'static str {
        match self.mode {
            None => "--dolby-vision",
            Some(VisionFallback::Profile81) => "--dolby-vision-81",
            Some(VisionFallback::Base) => "--dolby-vision-base",
        }
    }

    pub(super) fn accepts(self, data: &[u8]) -> bool {
        self.check(data).is_some()
    }

    fn check(self, mut data: &[u8]) -> Option<()> {
        for kind in [b"moov", b"trak", b"mdia", b"minf", b"stbl", b"stsd"] {
            data = child(data, kind)?;
        }
        let base = self.mode == Some(VisionFallback::Base);
        let mut entries = data.strip_prefix(&[0, 0, 0, 0, 0, 0, 0, 1])?;
        let mut boxes =
            super::take_box(&mut entries, if base { b"hvc1" } else { b"dvh1" })?.get(78..)?;
        if !entries.is_empty() {
            return None;
        }
        let mut hevc = None;
        let mut colour = None;
        let mut record = None;
        while !boxes.is_empty() {
            let kind = boxes.get(4..8)?.try_into().ok()?;
            let body = super::take_box(&mut boxes, kind)?;
            match kind {
                b"hvcC" if hevc.is_none() => hevc = Some(body),
                b"colr" if colour.is_none() => colour = Some(body),
                b"dvcC" | b"dvvC" | b"dvwC" if record.is_none() => record = Some((kind, body)),
                b"hvcC" | b"colr" | b"dvcC" | b"dvvC" | b"dvwC" => return None,
                _ => {}
            }
        }
        hevc?;
        if base {
            let transfer = match self.compatibility {
                1 => 16,
                4 => 18,
                _ => return None,
            };
            return (record.is_none() && matches!(colour?,
                [b'n', b'c', b'l', b'x', 0, 9, 0, t, 0, 9, 0] | [b'n', b'c', b'l', b'c', 0, 9, 0, t, 0, 9] if *t == transfer)).then_some(());
        }
        let (kind, c) = record?;
        (kind
            == if matches!(self.profile, 5 | 7) {
                b"dvcC"
            } else {
                b"dvvC"
            }
            && c.len() == 24
            && c[..2] == [1, 0]
            && c[2] >> 1 == self.profile
            && c[3] & 7 == if self.profile == 7 { 7 } else { 5 }
            && c[4] >> 4 == self.compatibility)
            .then_some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::DolbyVision;
    fn atom(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let size = u32::try_from(body.len() + 8).unwrap().to_be_bytes();
        [size.as_slice(), kind, body].concat()
    }
    fn map(profile: u8, compatibility: u8, flags: u8) -> Vec<u8> {
        let mut config = [0; 24];
        config[..5].copy_from_slice(&[1, 0, profile << 1, flags, compatibility << 4]);
        let kind = if matches!(profile, 5 | 7) {
            b"dvcC"
        } else {
            b"dvvC"
        };
        let description = [vec![0; 78], atom(b"hvcC", &[1]), atom(kind, &config)].concat();
        let mut data = [vec![0, 0, 0, 0, 0, 0, 0, 1], atom(b"dvh1", &description)].concat();
        for kind in [b"stsd", b"stbl", b"minf", b"mdia", b"trak", b"moov"] {
            data = atom(kind, &data);
        }
        data
    }
    #[test]
    fn vision_fallback_requires_one_compatible_base_description() {
        let spec = Signal {
            profile: 8,
            compatibility: 1,
            mode: Some(VisionFallback::Base),
        };
        let hlg = Signal {
            compatibility: 4,
            ..spec
        };
        let description = |transfer, extra: &[u8]| {
            let colour = atom(b"colr", &[110, 99, 108, 120, 0, 9, 0, transfer, 0, 9, 0]);
            let description = [vec![0; 78], atom(b"hvcC", &[1]), colour, extra.to_vec()].concat();
            let mut data = [vec![0, 0, 0, 0, 0, 0, 0, 1], atom(b"hvc1", &description)].concat();
            for kind in [b"stsd", b"stbl", b"minf", b"mdia", b"trak", b"moov"] {
                data = atom(kind, &data);
            }
            data
        };
        assert!(spec.accepts(&description(16, &[])));
        assert!(hlg.accepts(&description(18, &[])));
        assert!(!spec.accepts(&description(18, &[])));
        assert!(!hlg.accepts(&description(16, &[])));
        assert!(!spec.accepts(&map(8, 1, 5)));
        for kind in [b"dvcC", b"dvvC", b"dvwC", b"colr", b"hvcC"] {
            assert!(!spec.accepts(&description(16, &atom(kind, &[1]))));
        }
        assert!(!spec.accepts(&description(16, &[1, 2, 3])));
    }
    #[test]
    fn profile_seven_needs_both_layers_and_hdr10_compatibility() {
        let spec = Signal {
            profile: 7,
            compatibility: 6,
            mode: None,
        };
        for flags in 0..8 {
            assert_eq!(spec.accepts(&map(7, 6, flags)), flags == 7);
        }
        assert!(!spec.accepts(&map(7, 1, 7)));
        assert!(!spec.accepts(&map(8, 1, 5)));
        let mut bad = map(7, 6, 7);
        let at = bad.windows(4).position(|s| s == b"dvcC").unwrap();
        bad[at + 2] = b'v';
        assert!(!spec.accepts(&bad));
    }
    #[test]
    fn require_matching_picture_profile_and_single_layer_map() {
        for (profile, fallback, compatibility) in
            [(5, None, 0), (8, Some("hdr10"), 1), (8, Some("hlg"), 4)]
        {
            let fresh = VideoStream {
                index: 0,
                codec: "hevc".into(),
                profile: None,
                width: None,
                height: None,
                pixel_format: None,
                frame_rate: None,
                hdr: Some("Dolby Vision".into()),
                dolby_vision: Some(DolbyVision {
                    profile: Some(profile),
                    fallback: fallback.map(String::from),
                }),
                parameter_sets_in_stream_only: false,
                interlaced: false,
            };
            let spec = signal(&fresh, &fresh, false).unwrap();
            let ok = map(spec.profile, compatibility, 5);
            assert!(spec.accepts(&ok));
            for n in 0..ok.len() {
                assert!(!spec.accepts(&ok[..n]));
            }
            assert!(!spec.accepts(&map(spec.profile, compatibility, 7)));
            assert!(!spec.accepts(&map(spec.profile, compatibility + 1, 5)));
            assert!(!spec.accepts(&atom(b"free", &ok)));
            let mut stored = fresh.clone();
            stored.dolby_vision.as_mut().unwrap().profile = Some(7);
            assert!(signal(&fresh, &stored, false).is_none());
            assert!(signal(&stored, &stored, false).is_none());
            assert_eq!(
                signal(&stored, &stored, true).is_some(),
                fallback == Some("hdr10")
            );
            assert!(signal(&fresh, &fresh, true).is_none());
        }
    }

    #[test]
    fn a_map_must_list_all_three_kinds_of_header() {
        let map_as = |entry: &[u8; 4], kinds: &[u8], header: &[u8]| {
            let mut record = vec![0; 22];
            record.push(kinds.len() as u8);
            for kind in kinds {
                record.extend([0x80 | kind, 0, 1, 0, header.len() as u8]);
                record.extend(header);
            }
            let description = [vec![0; 78], atom(b"hvcC", &record)].concat();
            let entry = atom(entry, &description);
            let mut data = [vec![0, 0, 0, 0, 0, 0, 0, 1], entry].concat();
            for kind in [b"stsd", b"stbl", b"minf", b"mdia", b"trak", b"moov"] {
                data = atom(kind, &data);
            }
            data
        };
        let map = |kinds: &[u8], header: &[u8]| map_as(b"dvh1", kinds, header);
        assert!(has_headers(&map(&[32, 33, 34], &[1, 2])));
        assert!(has_headers(&map_as(b"hvc1", &[32, 33, 34], &[1, 2])));
        assert!(!has_headers(&map_as(b"avc1", &[32, 33, 34], &[1, 2])));
        assert!(!has_headers(&map(&[], &[1, 2])));
        assert!(!has_headers(&map(&[32, 33], &[1, 2])));
        assert!(!has_headers(&map(&[32, 33, 34], &[])));
        assert_eq!(header_kinds(&[0; 22]), None);
        assert_eq!(
            header_kinds(&[&[0; 22][..], &[1, 32, 0, 1, 0, 9]].concat()),
            None
        );
    }
}
