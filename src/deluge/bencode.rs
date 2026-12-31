//! Finding one's way through a .torrent file's bencoded values without reading past its end. By
//! itself, so that `proofs/` can compile it too.

/// A bencoded string at `at`, its length in digits, ":" and as many bytes: the bytes, and where
/// it ends.
pub(crate) fn string(data: &[u8], at: usize) -> Option<(&[u8], usize)> {
    let mut start = at;
    let mut len = 0usize;
    while let digit @ b'0'..=b'9' = *data.get(start)? {
        len = len
            .checked_mul(10)?
            .checked_add(usize::from(digit - b'0'))?;
        start += 1;
    }
    if start == at || data[start] != b':' {
        return None;
    }
    start += 1;
    let end = start.checked_add(len)?;
    Some((data.get(start..end)?, end))
}

/// Where the bencoded value at `at` ends. Nesting is bounded so a hostile file can't recurse
/// without end.
pub(crate) fn skip(data: &[u8], at: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut at = at;
    loop {
        match *data.get(at)? {
            b'i' => at += data.get(at..)?.iter().position(|b| *b == b'e')? + 1,
            b'l' | b'd' => {
                depth += 1;
                if depth > 64 {
                    return None;
                }
                at += 1;
                continue;
            }
            b'e' => {
                depth = depth.checked_sub(1)?;
                at += 1;
            }
            b'0'..=b'9' => at = string(data, at)?.1,
            _ => return None,
        }
        if depth == 0 {
            return Some(at);
        }
    }
}
