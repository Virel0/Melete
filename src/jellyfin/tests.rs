use super::testing::*;
use super::*;

fn key() -> Secret {
    Secret::for_tests(KEY)
}

#[tokio::test]
async fn fetches_an_items_primary_image_with_the_key_in_its_header_alone() {
    let (address, log) = start().await;
    let client = Client::new(&address, &key()).unwrap();
    for id in [FOUND, ALSO_FOUND] {
        let image = client.primary_image(id).await.unwrap();
        assert_eq!(
            image,
            Image {
                bytes: PNG.to_vec(),
                mime: "image/png".into()
            }
        );
    }
    let asked = log.lock().unwrap().clone();
    assert_eq!(asked.len(), 2);
    let first = &asked[0];
    assert_eq!(first.path, format!("/jf/Items/{FOUND}/Images/Primary"));
    assert_eq!(first.query, None, "nothing but the item id is sent");
    assert_eq!(first.authorization, format!("MediaBrowser Token=\"{KEY}\""));
    assert!(first.user_agent.starts_with("melete/"), "{first:?}");
    assert!(!first.path.contains(KEY));
}

#[tokio::test]
async fn each_failure_has_its_reason_and_names_neither_address_nor_key() {
    let (address, log) = start().await;
    let client = Client::new(&address, &key()).unwrap();
    for (id, failure) in [
        (MISSING, Failure::NotFound),
        (OVERSIZED, Failure::TooLarge),
        (OVERSIZED_STREAMED, Failure::TooLarge),
        (GIF, Failure::NotAnImage),
        (MISLABELLED, Failure::NotAnImage),
        (REDIRECTED, Failure::Failed),
    ] {
        assert_eq!(client.primary_image(id).await, Err(failure), "{id}");
        let reason = failure.reason();
        assert!(!reason.contains(KEY) && !reason.contains("127.0.0.1"));
    }
    // The redirect wasn't followed: one request for each item, none for where it pointed.
    assert_eq!(log.lock().unwrap().len(), 6);

    let wrong = Client::new(&address, &Secret::for_tests("not-the-key")).unwrap();
    assert_eq!(wrong.primary_image(FOUND).await, Err(Failure::KeyRefused));

    // Not an id: nothing is asked.
    let before = log.lock().unwrap().len();
    for id in [
        "../../System/Info",
        "a1a1",
        "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1?x=1",
    ] {
        assert_eq!(
            client.primary_image(id).await,
            Err(Failure::NotAnId),
            "{id}"
        );
    }
    assert_eq!(log.lock().unwrap().len(), before);
}

#[tokio::test]
async fn a_slow_or_unreachable_server_fails_in_time() {
    let (address, _) = start().await;
    let quick = Client::with_timeout(&address, &key(), Duration::from_millis(300)).unwrap();
    let started = std::time::Instant::now();
    assert_eq!(quick.primary_image(SLOW).await, Err(Failure::TimedOut));
    assert!(started.elapsed() < Duration::from_secs(3));

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let closed = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let gone = Client::new(&closed, &key()).unwrap();
    assert_eq!(gone.primary_image(FOUND).await, Err(Failure::Unreachable));
}

#[test]
fn refuses_an_address_or_key_it_cant_use_without_repeating_either() {
    for address in [
        "192.168.1.10:8096",
        "ftp://192.168.1.10",
        "http://alice:pw@192.168.1.10:8096",
        "http://192.168.1.10:8096/?api_key=x",
        "http://192.168.1.10:8096/#x",
    ] {
        let err = Client::new(address, &key()).err().unwrap().to_string();
        assert!(
            !err.contains("192.168.1.10") && !err.contains("pw"),
            "{err}"
        );
    }
    for bad in ["", "  ", "has\"quote", "line\nbreak"] {
        let err = Client::new("http://192.168.1.10:8096", &Secret::for_tests(bad))
            .err()
            .unwrap()
            .to_string();
        assert_eq!(err, "the Jellyfin API key given isn't one");
    }
    assert!(Client::new("https://192.168.1.10:8920/jellyfin", &key()).is_ok());
}

#[test]
fn knows_an_item_id() {
    assert!(is_item_id(FOUND));
    assert!(is_item_id(ALSO_FOUND));
    assert!(is_item_id(&FOUND.to_uppercase()));
    assert!(!is_item_id("a1a1"));
    assert!(!is_item_id("../a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1"));
    assert!(!is_item_id("a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1"));
}
