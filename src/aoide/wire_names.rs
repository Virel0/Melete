//! The names Aoide's records give a track and a playlist's source: `trackId` and
//! `sourcePlaylistId` (`track_id` and `source_playlist_id` in snake_case records). Records written
//! before the apps took these names carry the names of the server Aoide started on; [`renamed`]
//! gives such a record the current names, every other byte as it was. Push renames what it
//! stores, and a migration renamed what the log held before, so the log holds only these names.

use serde_json::Value;

/// A record's track: Melete's track id.
pub const TRACK: &str = "trackId";
/// [`TRACK`] in a snake_case record.
pub const TRACK_SNAKE: &str = "track_id";

/// Older names, each with the name it has now.
const RENAMES: [(&str, &str); 4] = [
    ("jellyfinId", TRACK),
    ("sourceJellyfinId", "sourcePlaylistId"),
    ("jellyfin_id", TRACK_SNAKE),
    ("source_jellyfin_id", "source_playlist_id"),
];

/// `raw` with every field named by an older name, at any depth (`fieldUpdatedAt` names the
/// fields it dates), renamed to its current one, every other byte as it was. None when there's
/// nothing to rename, when `raw` isn't JSON, or when an object would then hold a name twice.
pub fn renamed(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let (mut out, mut copied, mut i, mut any) = (String::new(), 0, 0, false);
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let end = string_end(bytes, i)?;
            if raw[end + 1..].trim_start().starts_with(':') {
                let name: String = serde_json::from_str(&raw[i..=end]).ok()?;
                if let Some(now) = current(&name) {
                    out.push_str(&raw[copied..i]);
                    out.push_str(&serde_json::to_string(now).ok()?);
                    copied = end + 1;
                    any = true;
                }
            }
            i = end;
        }
        i += 1;
    }
    if !any {
        return None;
    }
    out.push_str(&raw[copied..]);
    let mut expected: Value = serde_json::from_str(raw).ok()?;
    rename_within(&mut expected)?;
    let actual: Value = serde_json::from_str(&out).ok()?;
    (actual == expected).then_some(out)
}

/// The current name for an older one.
fn current(name: &str) -> Option<&'static str> {
    RENAMES
        .iter()
        .find(|(old, _)| *old == name)
        .map(|(_, now)| *now)
}

/// Renames the older names in `value`, at every depth; None when an object would hold a name
/// twice.
fn rename_within(value: &mut Value) -> Option<()> {
    match value {
        Value::Object(fields) => {
            for (old, now) in RENAMES {
                if let Some(held) = fields.remove(old)
                    && fields.insert(now.to_owned(), held).is_some()
                {
                    return None;
                }
            }
            fields.values_mut().try_for_each(rename_within)
        }
        Value::Array(items) => items.iter_mut().try_for_each(rename_within),
        _ => Some(()),
    }
}

/// The index of the quote that closes the string opening at `start`.
fn string_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return Some(i),
            _ => i += 1,
        }
    }
    None
}

#[cfg(test)]
mod tests;
