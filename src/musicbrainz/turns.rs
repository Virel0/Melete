//! When a request goes to MusicBrainz, and how it's tried again. Everything here shares one
//! request a second, and MusicBrainz is often busy: it then answers 503, sometimes only after
//! ten seconds. So what a person is waiting for ([`for_someone`]) goes ahead of background work,
//! is tried again until [`PATIENCE`] is up, and is given the last answer to the same request
//! when MusicBrainz is busy or slow; background work asks twice and comes back another time.

use std::collections::HashMap;

use super::*;

/// How long a person's request is tried for, all its tries together.
const PATIENCE: Duration = Duration::from_secs(30);
/// How long it's tried for when there's an earlier answer to give instead.
const BEFORE_EARLIER: Duration = Duration::from_secs(2);
/// How long what a search listed is believed without looking it up.
const FRESH: Duration = Duration::from_secs(6 * 3600);
/// How long an answer is given again when MusicBrainz gives none in time.
const EARLIER: Duration = Duration::from_secs(7 * 24 * 3600);
/// Answers kept at most, and the largest kept: in memory only, gone with a restart.
const ANSWERS: usize = 100;
const LARGEST: usize = 512 * 1024;
/// Songs, albums and artists of searches kept at most.
const SEEN: usize = 1000;

tokio::task_local! {
    static SOMEONE: ();
}

/// Runs `asking` as something a person is waiting for: every MusicBrainz request it makes goes
/// ahead of background work and is tried for longer.
pub async fn for_someone<F: Future>(asking: F) -> F::Output {
    SOMEONE.scope((), asking).await
}

/// Whether a person is waiting for what's asked now.
fn someone() -> bool {
    SOMEONE.try_with(|()| ()).is_ok()
}

/// Things kept for a while, the oldest forgotten once there are `most`.
struct Lately<T> {
    kept: HashMap<String, (Instant, T)>,
    most: usize,
}

impl<T: Clone> Lately<T> {
    fn new(most: usize) -> Self {
        Self {
            kept: HashMap::new(),
            most,
        }
    }

    fn keep(&mut self, key: String, thing: T) {
        if self.kept.len() >= self.most && !self.kept.contains_key(&key) {
            let oldest = self.kept.iter().min_by_key(|(_, (at, _))| *at);
            if let Some(oldest) = oldest.map(|(key, _)| key.clone()) {
                self.kept.remove(&oldest);
            }
        }
        self.kept.insert(key, (Instant::now(), thing));
    }

    fn get(&self, key: &str, within: Duration) -> Option<T> {
        let (at, thing) = self.kept.get(key)?;
        (at.elapsed() < within).then(|| thing.clone())
    }
}

/// Whose turn it is, and what was answered lately.
pub(super) struct Turns {
    /// When the next request may go.
    next: Mutex<Instant>,
    /// Background work waits here first, so at most one of its requests is ever ahead of a
    /// person's.
    behind: Mutex<()>,
    spacing: Duration,
    busy_wait: Duration,
    patience: Duration,
    /// Answers to people's requests, by address.
    answers: std::sync::Mutex<Lately<String>>,
    /// What searches listed, by id: asking for one needn't look it up again.
    songs: std::sync::Mutex<Lately<RecordingDetail>>,
    albums: std::sync::Mutex<Lately<ReleaseGroupDetail>>,
    artists: std::sync::Mutex<Lately<Artist>>,
}

/// The lock's contents, also after a panic elsewhere: what's kept is whole either way.
fn held<T>(lock: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    lock.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Turns {
    pub(super) fn new(spacing: Duration, busy_wait: Duration) -> Self {
        Self {
            next: Mutex::new(Instant::now()),
            behind: Mutex::new(()),
            spacing,
            busy_wait,
            patience: PATIENCE,
            answers: std::sync::Mutex::new(Lately::new(ANSWERS)),
            songs: std::sync::Mutex::new(Lately::new(SEEN)),
            albums: std::sync::Mutex::new(Lately::new(SEEN)),
            artists: std::sync::Mutex::new(Lately::new(SEEN)),
        }
    }

    /// Waits until a request may go: background work behind one another, people ahead of it.
    async fn wait(&self) {
        let _behind = if someone() {
            None
        } else {
            Some(self.behind.lock().await)
        };
        let mut next = self.next.lock().await;
        let now = Instant::now();
        if *next > now {
            tokio::time::sleep(*next - now).await;
        }
        *next = Instant::now() + self.spacing;
    }

    /// Keeps what a search listed.
    pub(super) fn saw_songs(&self, found: &[(i64, RecordingDetail)]) {
        let mut songs = held(&self.songs);
        for (_, song) in found {
            songs.keep(song.id.clone(), song.clone());
        }
    }

    pub(super) fn saw_albums(&self, found: &[(i64, ReleaseGroupDetail)]) {
        let mut albums = held(&self.albums);
        for (_, album) in found {
            albums.keep(album.id.clone(), album.clone());
        }
    }

    pub(super) fn saw_artists(&self, found: &[(i64, FoundArtist)]) {
        self.saw_named(found.iter().map(|(_, a)| (&a.id, &a.name)));
    }

    /// Keeps artists named in passing, by id and name.
    pub(super) fn saw_named<'a>(&self, named: impl Iterator<Item = (&'a String, &'a String)>) {
        let mut artists = held(&self.artists);
        for (id, name) in named {
            let artist = Artist {
                id: id.clone(),
                name: name.clone(),
            };
            artists.keep(id.clone(), artist);
        }
    }

    /// The song a search listed lately, for a person asking for it; and so an album, an artist.
    pub(super) fn song(&self, id: &str) -> Option<RecordingDetail> {
        someone()
            .then(|| held(&self.songs).get(id, FRESH))
            .flatten()
    }

    pub(super) fn album(&self, id: &str) -> Option<ReleaseGroupDetail> {
        someone()
            .then(|| held(&self.albums).get(id, FRESH))
            .flatten()
    }

    pub(super) fn artist(&self, id: &str) -> Option<Artist> {
        someone()
            .then(|| held(&self.artists).get(id, FRESH))
            .flatten()
    }
}

fn busy() -> Error {
    Error::Failed("busy; try again later".into())
}

impl Client {
    /// One request at its turn, tried again as its asker can wait; a redirect is handed back
    /// as it came.
    pub(super) async fn fetch(&self, url: &str) -> Result<Fetched, Error> {
        if someone() {
            return self.fetch_for_someone(url).await;
        }
        for attempt in 0..2 {
            if attempt > 0 {
                tokio::time::sleep(self.turns.busy_wait).await;
            }
            self.turns.wait().await;
            if let Some(fetched) = self.once(url).await? {
                return Ok(fetched);
            }
        }
        Err(busy())
    }

    /// A person's request: tried until it's answered or their patience is up. With an earlier
    /// answer to the same one kept, that's given as soon as MusicBrainz is busy, fails or is slow.
    async fn fetch_for_someone(&self, url: &str) -> Result<Fetched, Error> {
        let earlier = held(&self.turns.answers).get(url, EARLIER);
        let patience = match earlier {
            Some(_) => self.turns.patience.min(BEFORE_EARLIER),
            None => self.turns.patience,
        };
        let until = tokio::time::Instant::now() + patience;
        let mut why = busy();
        loop {
            let tried = async {
                self.turns.wait().await;
                self.once(url).await
            };
            match tokio::time::timeout_at(until, tried).await {
                Err(_) => break,
                Ok(Ok(Some(fetched))) => {
                    if let Fetched::Body(body) = &fetched
                        && body.len() <= LARGEST
                    {
                        held(&self.turns.answers).keep(url.to_owned(), body.clone());
                    }
                    return Ok(fetched);
                }
                Ok(Ok(None)) => why = busy(),
                Ok(Err(Error::Failed(reason))) => why = Error::Failed(reason),
                Ok(Err(refused)) => return Err(refused),
            }
            if earlier.is_some() {
                break;
            }
            // The next try waits its turn anyway: only a moment more, as a person is waiting.
            let pause = self.turns.busy_wait / 5;
            if tokio::time::Instant::now() + pause >= until {
                break;
            }
            tokio::time::sleep(pause).await;
        }
        match earlier {
            Some(body) => {
                tracing::info!(error = %why, "MusicBrainz didn't answer in time; gave its last answer");
                Ok(Fetched::Body(body))
            }
            None => Err(why),
        }
    }

    /// One request, now: `None` when MusicBrainz is busy.
    async fn once(&self, url: &str) -> Result<Option<Fetched>, Error> {
        let mut response = self
            .http
            .get(url)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|err| Error::Failed(err.without_url().to_string()))?;
        let status = response.status();
        if status == reqwest::StatusCode::SERVICE_UNAVAILABLE {
            return Ok(None);
        }
        if status == reqwest::StatusCode::NOT_FOUND {
            return Err(Error::NotFound);
        }
        if status.is_redirection() {
            let location = response.headers().get(reqwest::header::LOCATION);
            let location = location.and_then(|l| l.to_str().ok()).map(str::to_owned);
            return Ok(Some(Fetched::Moved(status, location)));
        }
        if status.is_client_error() {
            return Err(Error::Refused(format!("answered {status}")));
        }
        if !status.is_success() {
            return Err(Error::Failed(format!("answered {status}")));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|err| Error::Failed(err.without_url().to_string()))?
        {
            if body.len() + chunk.len() > MAX_BYTES {
                return Err(Error::Failed("its answer was too large".into()));
            }
            body.extend_from_slice(&chunk);
        }
        String::from_utf8(body)
            .map(|body| Some(Fetched::Body(body)))
            .map_err(|_| Error::Failed("its answer wasn't text".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A client whose person's patience is `patience`.
    async fn patient(busy_first: usize, patience: Duration) -> (Client, Arc<Log>) {
        let (mut client, log) = testing::start(busy_first).await;
        client.turns.patience = patience;
        (client, log)
    }
    type Log = std::sync::Mutex<Vec<String>>;
    use std::sync::Arc;

    fn asked(log: &Log) -> usize {
        log.lock().unwrap().len()
    }

    #[tokio::test]
    async fn a_persons_search_is_tried_past_two_busy_answers() {
        let (client, log) = patient(4, Duration::from_secs(20)).await;
        let found = for_someone(client.search("OK Computer", None))
            .await
            .unwrap();
        assert_eq!((found.len(), asked(&log)), (10, 5));
    }

    #[tokio::test]
    async fn a_person_waits_no_longer_than_their_patience() {
        let (client, _) = patient(usize::MAX, Duration::from_millis(200)).await;
        let started = Instant::now();
        let err = for_someone(client.search("OK Computer", None))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("busy"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[tokio::test]
    async fn a_busy_musicbrainz_gives_a_person_its_last_answer_to_the_same_search() {
        let (client, log) = patient(0, Duration::from_secs(20)).await;
        for _ in 0..2 {
            let found = for_someone(client.search("OK Computer", None)).await;
            assert_eq!(found.unwrap().len(), 10);
        }
        assert_eq!(asked(&log), 2, "asked for again while it answers");
        let kept = held(&client.turns.answers).kept.clone();
        // The same client once MusicBrainz is only ever busy.
        let (mut client, log) = patient(usize::MAX, Duration::from_secs(20)).await;
        let theirs = client.base.clone();
        client.turns.answers.get_mut().unwrap().kept = kept
            .into_iter()
            .map(|(url, answer)| {
                let path = url.split_once("/release").unwrap().1;
                (format!("{theirs}/release{path}"), answer)
            })
            .collect();
        let found = for_someone(client.search("OK Computer", None)).await;
        assert_eq!((found.unwrap().len(), asked(&log)), (10, 1), "one try");
        assert!(
            client.search("OK Computer", None).await.is_err(),
            "background"
        );
    }

    #[tokio::test]
    async fn a_person_goes_ahead_of_waiting_background_work() {
        let (fake, log) = testing::start(0).await;
        let spacing = Duration::from_millis(150);
        let client = Arc::new(
            Client::with_base(fake.base.clone(), spacing, Duration::from_millis(1)).unwrap(),
        );
        let background: Vec<_> = (0..5)
            .map(|n| {
                let client = client.clone();
                tokio::spawn(async move { client.search(&format!("album {n}"), None).await })
            })
            .collect();
        while asked(&log) == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        for_someone(client.search("theirs", None)).await.unwrap();
        let place = log
            .lock()
            .unwrap()
            .iter()
            .position(|l| l.contains("theirs"))
            .unwrap();
        assert!(place <= 2, "behind {place} of the background's");
        for one in background {
            one.await.unwrap().unwrap();
        }
        assert_eq!(asked(&log), 6);
    }

    #[tokio::test]
    async fn asking_for_what_a_search_listed_looks_nothing_up() {
        let (client, log) = testing::start(0).await;
        for_someone(async {
            client.find_songs("paranoid", None).await.unwrap();
            client.find_albums("ok computer", None).await.unwrap();
            client.find_artists("radiohead").await.unwrap();
            let song = client.recording(testing::PARANOID_ANDROID).await.unwrap();
            assert_eq!(song.releases[0].title, "OK Computer");
            let album = client.release_group(testing::OK_COMPUTER).await.unwrap();
            assert_eq!(album.first_release_date.as_deref(), Some("1997-05-21"));
            let artist = client.artist(testing::RADIOHEAD).await.unwrap();
            assert_eq!(artist.name, "Radiohead");
        })
        .await;
        assert_eq!(asked(&log), 3);
    }

    #[test]
    fn the_oldest_is_forgotten_first() {
        let mut lately = Lately::new(2);
        for (key, thing) in [("a", 1), ("b", 2), ("b", 3), ("c", 4)] {
            lately.keep(key.to_owned(), thing);
            std::thread::sleep(Duration::from_millis(2));
        }
        let get = |key| lately.get(key, FRESH);
        assert_eq!((get("a"), get("b"), get("c")), (None, Some(3), Some(4)));
        assert_eq!(lately.get("c", Duration::ZERO), None);
    }
}
