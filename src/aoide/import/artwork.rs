//! Playlists' chosen Jellyfin artwork, fetched from the old server when the admin gives its
//! address and API key for the run: each item's primary image once, kept as the playlist's
//! own image under its hash. Without the server, or when an image can't be had, the artwork's
//! id is cleared as before and the report says why.

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::jellyfin::{self, Failure};

use super::*;

/// What fetching playlists' Jellyfin artwork came to.
#[derive(Debug, Default)]
pub struct Artwork {
    /// Whether an old server was given to fetch from.
    pub asked: bool,
    /// Playlists that got their artwork as their own image.
    pub fetched: BTreeSet<String>,
    /// How many images were fetched (an item named by several playlists is fetched once).
    pub images: usize,
    /// Playlists whose artwork was left cleared, by the reason.
    pub failed: BTreeMap<&'static str, BTreeSet<String>>,
}

/// An item's image: its hash, type and bytes.
type Fetched = (String, String, Arc<Vec<u8>>);

/// Fetches the artwork playlist ops name, each item once.
pub(super) struct Fetcher<'a> {
    client: &'a jellyfin::Client,
    cache: HashMap<String, Result<Fetched, Failure>>,
    stored: HashSet<(i64, String)>,
    /// Images to keep, by Melete user.
    pub(super) images: Vec<(i64, ImageRow)>,
    pub(super) artwork: Artwork,
}

/// Why a record's artwork couldn't be written into it.
const UNWRITABLE: &str = "its record couldn't take the image";

/// The names a payload gives a playlist's image and its Jellyfin artwork, in the payload's own
/// style.
fn names(payload: &Value) -> (&'static str, &'static str) {
    if payload.get("artwork_item_id").is_some_and(Value::is_string) {
        ("image_hash", "artwork_item_id")
    } else {
        ("imageHash", "artworkItemId")
    }
}

/// Whether the record is a delete, which needs no picture.
fn is_delete(row: &OpRow, payload: &Value) -> bool {
    row.operation == "delete"
        || match payload.get("deleted") {
            Some(Value::Bool(b)) => *b,
            Some(Value::Number(n)) => n.as_f64().is_some_and(|n| n != 0.0),
            Some(Value::String(s)) => matches!(s.as_str(), "1" | "true"),
            _ => false,
        }
}

/// The payload with its image set to `hash`, stamped when its artwork was: added, or written
/// over a null. None when it can't be written so.
fn with_image(raw: &str, payload: &Value, hash: &str) -> Option<String> {
    let (image, artwork) = names(payload);
    let literal = format!("\"{hash}\"");
    let value = Value::String(hash.to_owned());
    let set = match payload.get(image) {
        None => add(raw, image, &literal, value)?,
        Some(Value::Null) => fill(raw, image, &literal, value)?,
        Some(_) => return None,
    };
    // Dated when the artwork was chosen, so a newer image of the playlist's own still wins.
    let stamps = payload.get("fieldUpdatedAt");
    match stamps.and_then(|s| s.get(artwork)) {
        Some(stamp @ Value::Number(_)) if stamps.is_some_and(|s| s.get(image).is_none()) => {
            add_within(
                &set,
                "fieldUpdatedAt",
                image,
                &stamp.to_string(),
                stamp.clone(),
            )
            .or(Some(set))
        }
        _ => Some(set),
    }
}

impl<'a> Fetcher<'a> {
    pub(super) fn new(client: &'a jellyfin::Client) -> Self {
        Self {
            client,
            cache: HashMap::new(),
            stored: HashSet::new(),
            images: Vec::new(),
            artwork: Artwork {
                asked: true,
                ..Artwork::default()
            },
        }
    }

    /// Sets a playlist record's image to its Jellyfin artwork, fetched, when it has artwork
    /// and no image of its own. The artwork's id is cleared afterwards, as without a server.
    pub(super) async fn fill(&mut self, row: &mut OpRow, user: i64) -> anyhow::Result<()> {
        let payload: Value = serde_json::from_str(&row.payload)
            .with_context(|| format!("op {} has a payload that isn't JSON", row.seq))?;
        let Some((_, item)) = field(&payload, JELLYFIN_PLAYLIST_IDS[0]) else {
            return Ok(());
        };
        let (image, _) = names(&payload);
        if is_delete(row, &payload) || payload.get(image).is_some_and(Value::is_string) {
            return Ok(());
        }
        let playlist = row.entity_id.clone();
        if !self.cache.contains_key(item) {
            let fetched = self.client.primary_image(item).await.map(|image| {
                self.artwork.images += 1;
                let hash = sha256_hex(&image.bytes);
                (hash, image.mime, Arc::new(image.bytes))
            });
            self.cache.insert(item.to_owned(), fetched);
        }
        let (hash, mime, bytes) = match &self.cache[item] {
            Ok(found) => found.clone(),
            Err(failure) => {
                self.failed(failure.reason(), playlist);
                return Ok(());
            }
        };
        let Some(written) = with_image(&row.payload, &payload, &hash) else {
            self.failed(UNWRITABLE, playlist);
            return Ok(());
        };
        row.payload = written;
        if self.stored.insert((user, hash.clone())) {
            let image = ImageRow {
                user_id: row.user_id.clone(),
                image_hash: hash,
                mime_type: mime,
                bytes: bytes.to_vec(),
                created_at: crate::db::now_ms(),
            };
            self.images.push((user, image));
        }
        self.artwork.fetched.insert(playlist);
        Ok(())
    }

    fn failed(&mut self, reason: &'static str, playlist: String) {
        self.artwork
            .failed
            .entry(reason)
            .or_default()
            .insert(playlist);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_image_is_added_or_filled_and_dated_as_the_artwork() {
        let hash = "ab".repeat(32);
        let cases = [
            (
                r#"{"id":"p","artworkItemId":"a1","fieldUpdatedAt":{"artworkItemId":17}}"#,
                format!(
                    r#"{{"imageHash":"{hash}","id":"p","artworkItemId":"a1","fieldUpdatedAt":{{"imageHash":17,"artworkItemId":17}}}}"#
                ),
            ),
            (
                r#"{"id":"p","artworkItemId":"a1","imageHash":null}"#,
                format!(r#"{{"id":"p","artworkItemId":"a1","imageHash":"{hash}"}}"#),
            ),
            (
                r#" {"id":"p","artwork_item_id":"a1","fieldUpdatedAt":{"artwork_item_id":5,"image_hash":9}}"#,
                format!(
                    r#" {{"image_hash":"{hash}","id":"p","artwork_item_id":"a1","fieldUpdatedAt":{{"artwork_item_id":5,"image_hash":9}}}}"#
                ),
            ),
        ];
        for (raw, expected) in cases {
            let payload: Value = serde_json::from_str(raw).unwrap();
            assert_eq!(with_image(raw, &payload, &hash), Some(expected), "{raw}");
        }
        let own = r#"{"id":"p","artworkItemId":"a1","imageHash":"cd"}"#;
        let payload: Value = serde_json::from_str(own).unwrap();
        assert_eq!(
            with_image(own, &payload, &hash),
            None,
            "its own image stays"
        );
    }
}
