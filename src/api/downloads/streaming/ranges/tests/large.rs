use super::*;

#[tokio::test]
async fn a_large_preview_keeps_the_full_offset_on_each_read_and_at_the_end() {
    let size = 80_000_000_000;
    let file = Arc::new(Sample::new(size));
    let head = get(request(Method::HEAD, None), file.clone()).await;
    assert_eq!(head.headers()[header::CONTENT_LENGTH], size.to_string());
    let past = get(
        request(Method::GET, Some("bytes=80000000000-")),
        file.clone(),
    )
    .await;
    assert_eq!(past.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(
        past.headers()[header::CONTENT_RANGE],
        format!("bytes */{size}")
    );
    assert_eq!(file.reads.load(Ordering::Relaxed), 0);

    // Cross 4 GiB on a request needing a second read, then seek near the end.
    let start = u64::from(u32::MAX);
    let end = start + MAX_READ as u64;
    let across = format!("bytes={start}-{end}");
    for (asked, first, last) in [
        (across.as_str(), start, end),
        ("bytes=79999999993-", size - 7, size - 1),
        ("bytes=-17", size - 17, size - 1),
    ] {
        let reply = get(request(Method::GET, Some(asked)), file.clone()).await;
        assert_eq!(reply.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            reply.headers()[header::CONTENT_RANGE],
            format!("bytes {first}-{last}/{size}")
        );
        assert_eq!(
            reply.headers()[header::CONTENT_LENGTH],
            (last - first + 1).to_string()
        );
        let expected = (first..=last).map(|i| (i % 251) as u8);
        assert!(
            bytes(reply).await.into_iter().eq(expected),
            "wrong bytes for {asked}"
        );
    }
}
