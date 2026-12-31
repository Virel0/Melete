//! Magnet links: written as Deluge takes them, and the info hash in one.

use super::is_hash;

/// A magnet link as Deluge takes one: `magnet:?` and `xt=urn:btih:` in small letters and
/// unescaped, whichever way it was written; None for any other link.
pub fn magnet(link: &str) -> Option<String> {
    const SCHEME: &str = "magnet:?";
    const HASH: &str = "urn:btih:";
    let (scheme, query) = link.trim().split_at_checked(SCHEME.len())?;
    if !scheme.eq_ignore_ascii_case(SCHEME) {
        return None;
    }
    let part = |pair: &str| {
        let hash = pair.split_once('=').and_then(|(key, value)| {
            let key = key.to_ascii_lowercase();
            let value = value.replace("%3A", ":").replace("%3a", ":");
            let (kind, hash) = value.split_at_checked(HASH.len())?;
            let is = (key == "xt" || key.starts_with("xt.")) && kind.eq_ignore_ascii_case(HASH);
            is.then(|| format!("xt={HASH}{hash}"))
        });
        hash.unwrap_or_else(|| pair.to_owned())
    };
    let query = query.replace("&amp;", "&");
    let parts: Vec<String> = query.split('&').map(part).collect();
    Some(format!("{SCHEME}{}", parts.join("&")))
}

/// The info hash in a magnet link (hex, or base32 as some trackers write it).
pub fn magnet_hash(uri: &str) -> Option<String> {
    let uri = magnet(uri)?;
    let query = uri.strip_prefix("magnet:?")?;
    // Deluge takes the last one when a link has several.
    let btih = query
        .split('&')
        .rev()
        .find_map(|pair| pair.strip_prefix("xt=urn:btih:"))?
        .split(['&', '%'])
        .next()?;
    if is_hash(btih) {
        return Some(btih.to_ascii_lowercase());
    }
    // Base32, 32 characters for 20 bytes.
    if btih.len() != 32 {
        return None;
    }
    let mut bits: u64 = 0;
    let mut count = 0;
    let mut bytes = Vec::with_capacity(20);
    for c in btih.bytes() {
        let value = match c.to_ascii_uppercase() {
            c @ b'A'..=b'Z' => c - b'A',
            c @ b'2'..=b'7' => c - b'2' + 26,
            _ => return None,
        };
        bits = (bits << 5) | u64::from(value);
        count += 5;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
            bits &= (1 << count) - 1;
        }
    }
    Some(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
