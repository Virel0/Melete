use super::*;

#[test]
fn delivery_adapts_to_repeated_slowdowns_and_recovers_without_oscillating() {
    let mut window = Window::Full;
    let mut delivered = 0;
    for _ in 0..16 {
        // Four MiB at 320 KiB/s, then four MiB at 3200 KiB/s.
        for (rate, reads, expected_full) in [(320, 31, 1), (3200, 17, 15)] {
            let start = delivered;
            let mut full = 0;
            for _ in 0..reads {
                let bytes = window.bytes();
                assert!(bytes == MAX_READ || bytes == MAX_READ / 2);
                full += usize::from(bytes == MAX_READ);
                delivered += bytes;
                window.observed(Duration::from_millis(bytes as u64 * 1000 / (1024 * rate)));
            }
            assert_eq!(delivered - start, 4 * 1024 * 1024);
            assert_eq!(full, expected_full);
        }
    }
}

#[test]
fn fixed_latency_gets_one_trial_and_an_isolated_cache_hit_does_not_end_buffering() {
    let mut window = Window::Full;
    window.observed(Duration::from_millis(600));
    assert_eq!(window.bytes(), MAX_READ / 2);
    for _ in 0..64 {
        window.observed(Duration::from_millis(600));
        assert_eq!(window.bytes(), MAX_READ);
    }
    window.observed(Duration::from_millis(40));
    window.observed(Duration::from_secs(3));
    for ms in [0, 320, 120, 310, 90] {
        window.observed(Duration::from_millis(ms));
        assert_eq!(window.bytes(), MAX_READ / 2);
    }
    window.observed(Duration::from_millis(90));
    assert_eq!(window.bytes(), MAX_READ);
}

#[tokio::test]
async fn a_stalled_range_shrinks_on_demand_and_a_seek_starts_fresh() {
    let file = Arc::new(Sample {
        first_delay: Some(Duration::from_millis(510)),
        ..Sample::new((MAX_READ * 5) as u64)
    });
    let mut body = get(request(Method::GET, Some("bytes=3-")), file.clone())
        .await
        .into_body();
    let first = body.frame().await.unwrap().unwrap().into_data().unwrap();
    assert_eq!(first.len(), MAX_READ);
    tokio::task::yield_now().await;
    assert_eq!(file.reads.load(Ordering::Relaxed), 1);
    let next = body.frame().await.unwrap().unwrap().into_data().unwrap();
    assert_eq!(next.len(), MAX_READ / 2);
    let expected: Vec<_> = (3..3 + MAX_READ + MAX_READ / 2)
        .map(|i| (i % 251) as u8)
        .collect();
    assert_eq!([first, next].concat(), expected);
    drop(body);
    assert_eq!(file.reads.load(Ordering::Relaxed), 2);

    let end = MAX_READ * 3 + 7;
    let asked = format!("bytes=11-{end}");
    let response = get(request(Method::GET, Some(&asked)), file.clone()).await;
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    let mut body = response.into_body();
    let first = body.frame().await.unwrap().unwrap().into_data().unwrap();
    assert_eq!(first.len(), MAX_READ);
    let tail = body.collect().await.unwrap().to_bytes();
    let expected: Vec<_> = (11..=end).map(|i| (i % 251) as u8).collect();
    assert_eq!([first, tail].concat(), expected);
}
