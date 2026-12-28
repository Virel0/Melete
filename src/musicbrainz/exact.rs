//! Finding exactly one thing by what another service says of it: a song by its ISRC, an album
//! by its title and artist or its barcode, and an artist by the titles of their albums. What's
//! found is kept as a search's results are, so asking for one looks nothing up again.

use super::*;

/// Release groups an answer about an artist's albums has at most.
const ALBUMS: &str = "100";

#[derive(Deserialize)]
struct Groups {
    #[serde(rename = "release-groups", default)]
    release_groups: Vec<ReleaseGroupDetail>,
}

/// The ways a barcode may be written: MusicBrainz has it as printed, other services with
/// leading zeros left out or added.
fn written(barcode: &str) -> Vec<String> {
    let bare = barcode.trim().trim_start_matches('0');
    if bare.is_empty() || bare.len() > 14 || !bare.bytes().all(|b| b.is_ascii_digit()) {
        return Vec::new();
    }
    let mut all: Vec<String> = [0, 12, 13]
        .into_iter()
        .map(|width| format!("{bare:0>width$}"))
        .collect();
    all.dedup();
    all
}

impl Client {
    /// The songs with this ISRC, each with its artists and releases; none for a code that
    /// isn't one.
    pub async fn songs_with_isrc(&self, code: &str) -> Result<Vec<RecordingDetail>, Error> {
        if !is_isrc(code) {
            return Ok(Vec::new());
        }
        let found: RecordingSearch = self.find("recording", format!("isrc:{code}")).await?;
        let scored: Vec<_> = found.recordings.iter().map(|r| (100, r.clone())).collect();
        self.turns.saw_songs(&scored);
        Ok(found.recordings)
    }

    /// Albums (release groups) by `artist` called any of `titles`, each as a phrase.
    pub async fn albums_called(
        &self,
        titles: &[String],
        artist: &str,
    ) -> Result<Vec<ReleaseGroupDetail>, Error> {
        if titles.is_empty() {
            return Ok(Vec::new());
        }
        let titles: Vec<String> = titles
            .iter()
            .map(|t| format!("releasegroup:{}", phrase(t)))
            .collect();
        let query = format!("artist:{} AND ({})", phrase(artist), titles.join(" OR "));
        let found: Groups = self.find_up_to("release-group", query, ALBUMS).await?;
        let scored: Vec<_> = found
            .release_groups
            .iter()
            .map(|g| (100, g.clone()))
            .collect();
        self.turns.saw_albums(&scored);
        let credits = found.release_groups.iter().flat_map(|g| &g.artist_credit);
        self.turns
            .saw_named(credits.map(|c| (&c.artist.id, &c.artist.name)));
        Ok(found.release_groups)
    }

    /// The releases with this barcode, however its leading zeros are written.
    pub async fn with_barcode(&self, barcode: &str) -> Result<Vec<Found>, Error> {
        let written = written(barcode);
        if written.is_empty() {
            return Ok(Vec::new());
        }
        let query = format!("barcode:({})", written.join(" OR "));
        let found: Search = self.find("release", query).await?;
        Ok(found.releases)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_barcode_is_looked_for_as_each_way_its_zeros_are_written() {
        assert_eq!(
            written("602455816658"),
            ["602455816658", "0602455816658"],
            "a UPC, and the EAN it is"
        );
        assert_eq!(
            written("0075678671173"),
            ["75678671173", "075678671173", "0075678671173"]
        );
        assert!(written("").is_empty());
        assert!(written("000").is_empty());
        assert!(written("12 OR artist:x").is_empty(), "never a query");
    }

    #[tokio::test]
    async fn what_was_found_exactly_isnt_looked_up_again() {
        let (client, log) = testing::start(0).await;
        for_someone(async {
            let songs = client.songs_with_isrc(testing::PARANOID_ISRC).await;
            assert_eq!(songs.unwrap()[0].id, testing::PARANOID_ANDROID);
            let titles = ["OK Computer".to_owned()];
            let albums = client.albums_called(&titles, "Radiohead").await.unwrap();
            assert_eq!(albums[0].id, testing::OK_COMPUTER);
            let asked = log.lock().unwrap().len();
            client.recording(testing::PARANOID_ANDROID).await.unwrap();
            client.release_group(testing::OK_COMPUTER).await.unwrap();
            client.artist(testing::RADIOHEAD).await.unwrap();
            assert_eq!(log.lock().unwrap().len(), asked);
        })
        .await;
        assert!(client.songs_with_isrc("no code").await.unwrap().is_empty());
        assert!(client.with_barcode("x").await.unwrap().is_empty());
        assert!(client.albums_called(&[], "x").await.unwrap().is_empty());
        assert_eq!(log.lock().unwrap().len(), 2, "nothing asked without a code");
    }
}
