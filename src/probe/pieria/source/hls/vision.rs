//! Require agreement between the selected picture, fresh probe and map.
//! The client's Dolby Vision setting covers single-layer profiles 5 and 8.
use crate::probe::VideoStream;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Signal {
    profile: u8,
    compatibility: u8,
}

pub(super) fn signal(video: &VideoStream, stored: &VideoStream) -> Option<Signal> {
    if video.codec != "hevc"
        || video.hdr.as_deref() != Some("Dolby Vision")
        || video.dolby_vision != stored.dolby_vision
    {
        return None;
    }
    let record = video.dolby_vision.as_ref()?;
    let (profile, compatibility) = match (record.profile?, record.fallback.as_deref()) {
        (5, None) => (5, 0),
        (8, Some("hdr10")) => (8, 1),
        (8, Some("hlg")) => (8, 4),
        _ => return None,
    };
    Some(Signal {
        profile,
        compatibility,
    })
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
    let description = super::take_box(&mut entries, b"dvh1")?.get(78..)?;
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
    pub(super) fn accepts(self, data: &[u8]) -> bool {
        self.config(data).is_some_and(|c| {
            c.len() == 24 && c[..2] == [1, 0]
                && c[2] >> 1 == self.profile
                && c[3] & 7 == 5 // RPU and base present, no enhancement layer
                && c[4] >> 4 == self.compatibility
        })
    }

    fn config(self, data: &[u8]) -> Option<&[u8]> {
        let description = description(data)?;
        child(description, b"hvcC")?;
        child(
            description,
            if self.profile == 5 { b"dvcC" } else { b"dvvC" },
        )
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
        let kind = if profile == 5 { b"dvcC" } else { b"dvvC" };
        let description = [vec![0; 78], atom(b"hvcC", &[1]), atom(kind, &config)].concat();
        let mut data = [vec![0, 0, 0, 0, 0, 0, 0, 1], atom(b"dvh1", &description)].concat();
        for kind in [b"stsd", b"stbl", b"minf", b"mdia", b"trak", b"moov"] {
            data = atom(kind, &data);
        }
        data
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
            };
            let spec = signal(&fresh, &fresh).unwrap();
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
            assert!(signal(&fresh, &stored).is_none());
            assert!(signal(&stored, &stored).is_none());
        }
    }

    #[test]
    fn a_map_must_list_all_three_kinds_of_header() {
        let map = |kinds: &[u8], header: &[u8]| {
            let mut record = vec![0; 22];
            record.push(kinds.len() as u8);
            for kind in kinds {
                record.extend([0x80 | kind, 0, 1, 0, header.len() as u8]);
                record.extend(header);
            }
            let description = [vec![0; 78], atom(b"hvcC", &record)].concat();
            let entry = atom(b"dvh1", &description);
            let mut data = [vec![0, 0, 0, 0, 0, 0, 0, 1], entry].concat();
            for kind in [b"stsd", b"stbl", b"minf", b"mdia", b"trak", b"moov"] {
                data = atom(kind, &data);
            }
            data
        };
        assert!(has_headers(&map(&[32, 33, 34], &[1, 2])));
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
