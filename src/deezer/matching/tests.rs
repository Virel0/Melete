use super::super::testing::{self as fake, asked};
use super::*;
use crate::musicbrainz::testing as mb_fake;

fn ask(kind: &str, id: i64) -> NewRequest {
    NewRequest {
        kind: kind.into(),
        deezer_id: Some(id),
        ..NewRequest::default()
    }
}

type Asked = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// What a request is made of: artist, album, recording, title and artist's name.
fn by_what(new: NewRequest) -> Asked {
    assert_eq!(new.deezer_id, None);
    (
        new.mb_artist_id,
        new.mb_release_group_id,
        new.mb_recording_id,
        new.title,
        new.artist,
    )
}

async fn matched(kind: &str, id: i64) -> Result<Asked, Refused> {
    let (deezer, _) = fake::start().await;
    let (mb, _) = mb_fake::start(0).await;
    on_musicbrainz(Some(&deezer), Some(&mb), ask(kind, id))
        .await
        .map(by_what)
}

/// [`super::on_musicbrainz`], as someone asking waits for it.
async fn on_musicbrainz(
    deezer: Option<&Client>,
    mb: Option<&musicbrainz::Client>,
    new: NewRequest,
) -> Result<NewRequest, Refused> {
    super::on_musicbrainz(deezer, mb, new, Duration::from_secs(40)).await
}

fn some(text: &str) -> Option<String> {
    Some(text.to_owned())
}

#[tokio::test]
async fn an_artist_is_the_one_of_the_name_who_made_their_albums() {
    assert_eq!(
        matched("artist", fake::RADIOHEAD).await,
        Ok((some(mb_fake::RADIOHEAD), None, None, None, None)),
        "by Kid A and OK Computer, its edition left out"
    );
    let Err(Refused::Invalid(why)) = matched("artist", fake::OTHER_RADIOHEAD).await else {
        panic!("a band of the name with other albums isn't Radiohead");
    };
    assert!(
        why.starts_with("it can't be told for sure which artist on MusicBrainz “Radiohead” is"),
        "{why}"
    );
}

#[tokio::test]
async fn an_album_is_found_by_its_name_else_by_its_barcode() {
    let (deezer, _) = fake::start().await;
    let (mb, log) = mb_fake::start(0).await;
    for (id, barcode_asked) in [(fake::OK_COMPUTER, false), (fake::OK_COMPUTER_DELUXE, true)] {
        log.lock().unwrap().clear();
        let found = on_musicbrainz(Some(&deezer), Some(&mb), ask("album", id)).await;
        assert_eq!(
            by_what(found.unwrap()),
            (None, some(mb_fake::OK_COMPUTER), None, None, None)
        );
        let by_barcode = log
            .lock()
            .unwrap()
            .iter()
            .any(|l| l == "search barcode:(634904086824 OR 0634904086824)");
        assert_eq!(by_barcode, barcode_asked);
    }
    assert!(matches!(
        matched("album", fake::UNKNOWN_ALBUM).await,
        Err(Refused::Invalid(why)) if why.contains("which album on MusicBrainz “Nothing” is")
    ));
}

#[tokio::test]
async fn a_song_is_its_codes_recording_else_its_title_and_artist() {
    assert_eq!(
        matched("song", fake::PARANOID_ANDROID).await,
        Ok((None, None, some(mb_fake::PARANOID_ANDROID), None, None))
    );
    // A code that's another song's isn't believed.
    assert_eq!(
        matched("song", fake::WRONG_CODE).await,
        Ok((None, None, None, some("Lucky"), some("Radiohead")))
    );
    // Without MusicBrainz a song is still asked for, but not an album.
    let (deezer, _) = fake::start().await;
    let by_name = on_musicbrainz(Some(&deezer), None, ask("song", fake::CREEP)).await;
    assert_eq!(
        by_what(by_name.unwrap()),
        (None, None, None, some("Creep"), some("Radiohead"))
    );
    assert_eq!(
        on_musicbrainz(Some(&deezer), None, ask("album", fake::OK_COMPUTER))
            .await
            .map(by_what),
        Err(Refused::NoMusicBrainz)
    );
}

#[tokio::test]
async fn whats_asked_for_by_deezers_id_is_asked_for_by_nothing_else() {
    let (deezer, log) = fake::start().await;
    let refused = |new: NewRequest| {
        let deezer = &deezer;
        async move {
            let refused = on_musicbrainz(Some(deezer), None, new).await;
            refused.map(by_what).unwrap_err()
        }
    };
    let alone =
        Refused::Invalid("something found on Deezer is asked for by deezer_id alone".into());
    let titled = NewRequest {
        title: some("Creep"),
        ..ask("song", fake::CREEP)
    };
    assert_eq!(refused(titled).await, alone);
    let season = NewRequest {
        season: Some(1),
        ..ask("artist", 1)
    };
    assert_eq!(refused(season).await, alone);
    for (new, why) in [
        (ask("movie", 1), "deezer_id is for an artist, album or song"),
        (ask("song", 0), "deezer_id isn't a Deezer id"),
    ] {
        assert_eq!(refused(new).await, Refused::Invalid(why.into()));
    }
    assert!(asked(&log).is_empty(), "nothing asked of Deezer");
    assert_eq!(
        refused(ask("song", 999)).await,
        Refused::Invalid("Deezer has no such song".into())
    );
    assert!(matches!(
        on_musicbrainz(None, None, ask("song", 1)).await.map(by_what),
        Err(Refused::Conflict(why)) if why.contains("is off")
    ));
}

#[tokio::test]
async fn a_service_out_of_reach_is_said_to_be() {
    let gone = Client::with_base("http://127.0.0.1:1".into(), Duration::ZERO).unwrap();
    let (mb, _) = mb_fake::start(0).await;
    assert_eq!(
        on_musicbrainz(Some(&gone), Some(&mb), ask("album", 1))
            .await
            .map(by_what),
        Err(Refused::Outside("Deezer"))
    );
}

fn group(title: &str, artists: &[(&str, &str)]) -> ReleaseGroupDetail {
    let credit: Vec<_> = artists
        .iter()
        .map(|(id, name)| serde_json::json!({"name": name, "artist": {"id": id, "name": name}}))
        .collect();
    serde_json::from_value(serde_json::json!({
        "id": title, "title": title, "primary-type": "Album", "artist-credit": credit,
    }))
    .unwrap()
}

#[test]
fn an_artist_is_told_by_most_of_the_albums_or_not_at_all() {
    let titles = |t: &[&str]| t.iter().map(|t| (*t).to_owned()).collect::<Vec<_>>();
    let (us, uk) = (("us", "Nirvana"), ("uk", "Nirvana"));
    let theirs = titles(&["Bleach", "Nevermind", "In Utero"]);
    let groups = [
        group("Bleach", &[us]),
        group("Nevermind", &[us]),
        group("Nevermind", &[us]),
        group("In Utero", &[us, ("other", "Someone")]),
        group("Nevermind", &[uk]),
        group("All of Us", &[uk]),
        group("In Utero", &[("tribute", "Nirvana Tribute")]),
    ];
    assert_eq!(who(&groups, "nirvana", &theirs).as_deref(), Some("us"));
    // Two of the name with much the same albums, one album of several, and none.
    let even = [group("Bleach", &[us]), group("Nevermind", &[us, uk])];
    assert_eq!(who(&even, "Nirvana", &theirs), None);
    assert_eq!(who(&groups[..1], "Nirvana", &theirs), None);
    assert_eq!(who(&[], "Nirvana", &theirs), None);
    // Their only album isn't enough: another of the name may be the one with it.
    assert_eq!(who(&groups, "Nirvana", &titles(&["Bleach"])), None);
    // Nor are two of many, which anyone's could be called.
    let many = titles(&["Live", "Home", "A", "B", "C", "D", "E"]);
    let common = [group("Live", &[us]), group("Home", &[us])];
    assert_eq!(who(&common, "Nirvana", &many), None);
    assert_eq!(
        who(&common, "Nirvana", &many[..6]).as_deref(),
        Some("us"),
        "a third of them is"
    );
    // A compilation's stand-in is no one.
    let various = (VARIOUS_ARTISTS, "Various Artists");
    let hits = [group("Hits", &[various]), group("More Hits", &[various])];
    assert_eq!(
        who(&hits, "Various Artists", &titles(&["Hits", "More Hits"])),
        None
    );
}

#[test]
fn titles_are_albums_first_without_their_editions_each_once() {
    let album = |kind: &str, title: &str| -> Album {
        serde_json::from_value(serde_json::json!({"id": 1, "title": title, "record_type": kind}))
            .unwrap()
    };
    let all = vec![
        album("single", "Dial Drunk"),
        album("album", "Stick Season (Deluxe)"),
        album("ep", "Cape Elizabeth"),
        album("album", "Stick Season"),
        album("album", "(What's the Story)"),
        album("album", "?!"),
    ];
    assert_eq!(
        titles(all, "dial drunk"),
        ["Stick Season", "(What's the Story)", "Cape Elizabeth"],
        "and not one that's only their name"
    );
}
