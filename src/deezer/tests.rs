use super::testing::{self, asked};
use super::*;

#[tokio::test]
async fn searches_send_only_the_words_without_deezers_query_signs() {
    let (client, log) = testing::start().await;
    let songs = client.songs(" artist:\"radiohead\"  creep ").await.unwrap();
    assert_eq!(songs[0].title, "Creep");
    assert_eq!(
        (songs[0].artist(), songs[0].album()),
        ("Radiohead", Some("OK Computer"))
    );
    assert!(client.artists(" \":\" ").await.unwrap().is_empty());
    assert_eq!(asked(&log), ["search track artist radiohead creep"]);
}

#[tokio::test]
async fn an_error_in_an_answer_is_an_error_and_nothing_there_is_nothing() {
    let (client, _) = testing::start().await;
    let quota = client.artists("quota").await.unwrap_err().to_string();
    assert_eq!(quota, "Deezer answered with error 4");
    let broken = client.albums("broken").await.unwrap_err().to_string();
    assert!(broken.starts_with("Deezer answered 500"), "{broken}");
    assert_eq!(client.album(999).await.unwrap(), None);
    assert_eq!(client.song(999).await.unwrap(), None);
    assert!(client.artist_albums(999).await.unwrap().is_empty());
}

#[tokio::test]
async fn out_of_reach_it_doesnt_say_what_was_searched_for() {
    let gone = Client::with_base("http://127.0.0.1:1".into(), Duration::ZERO).unwrap();
    let why = gone.songs("a private song").await.unwrap_err().to_string();
    assert!(why.starts_with("Deezer: "), "{why}");
    assert!(!why.contains("private"), "{why}");
}

#[tokio::test]
async fn requests_keep_apart() {
    let (fake, log) = testing::start().await;
    let slow = Client::with_base(fake.base.clone(), Duration::from_millis(40)).unwrap();
    let from = Instant::now();
    let (a, b, c) = tokio::join!(slow.artists("x"), slow.albums("x"), slow.songs("x"));
    assert!(a.is_ok() && b.is_ok() && c.is_ok());
    assert!(from.elapsed() >= Duration::from_millis(80));
    assert_eq!(asked(&log).len(), 3);
}

#[tokio::test]
async fn a_row_that_cant_be_read_doesnt_lose_the_rest() {
    let (client, _) = testing::start().await;
    let albums = client.artist_albums(testing::RADIOHEAD).await.unwrap();
    let titles: Vec<&str> = albums.iter().map(|a| a.title.as_str()).collect();
    assert_eq!(titles, ["OK Computer (Deluxe)", "Radiohead", "Kid A"]);
}
