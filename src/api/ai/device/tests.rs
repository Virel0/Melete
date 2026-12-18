use super::*;

fn with(headers: &[(header::HeaderName, &str)]) -> Request {
    let mut request = axum::http::Request::get("/");
    for (name, value) in headers {
        request = request.header(name, *value);
    }
    request.body(Body::empty()).unwrap()
}

#[test]
fn a_range_stands_only_while_if_range_names_the_file() {
    let etag = "\"abc\"";
    let kept = without_stale_range(
        with(&[(header::RANGE, "bytes=5-"), (header::IF_RANGE, etag)]),
        etag,
    );
    assert_eq!(kept.headers()[header::RANGE], "bytes=5-");
    assert!(kept.headers().get(header::IF_RANGE).is_none());
    for other in ["\"old\"", "Tue, 15 Dec 2026 10:00:00 GMT"] {
        let dropped = without_stale_range(
            with(&[(header::RANGE, "bytes=5-"), (header::IF_RANGE, other)]),
            etag,
        );
        assert!(dropped.headers().get(header::RANGE).is_none(), "{other}");
    }
    let plain = without_stale_range(with(&[(header::RANGE, "bytes=5-")]), etag);
    assert_eq!(plain.headers()[header::RANGE], "bytes=5-");
}

#[test]
fn each_person_downloads_two_at_once() {
    let downloads: Arc<Downloads> = Arc::default();
    let first = Downloading::start(&downloads, 1).unwrap();
    let _second = Downloading::start(&downloads, 1).unwrap();
    assert!(Downloading::start(&downloads, 1).is_none());
    assert!(
        Downloading::start(&downloads, 2).is_some(),
        "others aren't held up"
    );
    drop(first);
    assert!(Downloading::start(&downloads, 1).is_some());
}
