//! A conventional MP4 with the index at the end usually starts with
//! ftyp, optional padding, then a large mdat. Only guess where the next
//! box starts. Never search inside media bytes or read ahead over SFTP.
/// Predict the first box after the media data in a tail-indexed movie.
pub(super) fn suffix(prefix: &[u8], size: u64) -> Option<u64> {
    let mut at = 0usize;
    for _ in 0..16 {
        let bytes = prefix.get(at..)?;
        let kind = bytes.get(4..8)?;
        let (len, header) = match u32::from_be_bytes(bytes[..4].try_into().ok()?) {
            0 => return None,
            1 => (u64::from_be_bytes(bytes.get(8..16)?.try_into().ok()?), 16),
            len => (u64::from(len), 8),
        };
        if len < header {
            return None;
        }
        let end = (at as u64).checked_add(len)?;
        match kind {
            b"ftyp" if at == 0 && len >= header + 8 && len.is_multiple_of(4) => (),
            b"free" | b"skip" | b"wide" if at > 0 => (),
            b"mdat" if at > 0 && len > header => {
                let tail = size.checked_sub(end)?;
                return (end >= prefix.len() as u64
                    && end > size / 2
                    && (8..=16 * 1024 * 1024).contains(&tail))
                .then_some(end);
            }
            // Includes a front-loaded moov and fragmented movies.
            _ => return None,
        }
        at = end.try_into().ok()?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const FTYP: &[u8] = b"\0\0\0\x10ftypisom\0\0\0\0";

    #[test]
    fn extended_size_and_padding_can_point_beyond_four_gib() {
        let at = 80u64 << 30;
        let mut prefix = [FTYP, b"\0\0\0\x08free\0\0\0\x01mdat"].concat();
        let length = at - (prefix.len() as u64 - 8);
        prefix.extend_from_slice(&length.to_be_bytes());
        assert_eq!(suffix(&prefix, at + 4096), Some(at));
        for n in 0..prefix.len() {
            assert_eq!(suffix(&prefix[..n], at + 4096), None);
        }
        assert_eq!(suffix(&prefix, at), None);
        assert_eq!(suffix(&prefix, at + 7), None);
        assert_eq!(suffix(&prefix, at + (16 << 20) + 1), None);
        prefix[32..].fill(255);
        assert_eq!(suffix(&prefix, at + 4096), None);
    }

    #[test]
    fn skip_front_loaded_unknown_malformed_and_excessive_boxes() {
        let mdat = b"\0\x10\0\0mdat";
        let size = 2 << 20;
        assert_eq!(suffix(mdat, size), None);
        for bytes in [
            b"\0\0\0\x08moov",
            b"\0\0\0\x08moof",
            b"\0\0\0\x08sidx",
            b"\0\0\0\x07free",
            b"\0\0\0\0mdat",
            b"\0\0\0\x08mdat",
        ] {
            assert_eq!(suffix(&[FTYP, bytes, mdat].concat(), size), None);
        }
        let padding = b"\0\0\0\x08free".repeat(15);
        assert_eq!(suffix(&[FTYP, &padding, mdat].concat(), size), None);
    }
}
