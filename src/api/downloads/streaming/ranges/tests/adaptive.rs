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

#[test]
fn an_early_prefix_grows_with_the_link_and_backs_off_on_fixed_latency() {
    let mut fast = Window::Opening;
    assert_eq!(fast.bytes(), 64 * 1024);
    fast.observed(Duration::from_millis(70));
    assert_eq!(fast.bytes(), MAX_READ);

    let mut slow = Window::Opening;
    slow.observed(Duration::from_millis(280));
    assert_eq!(slow.bytes(), MAX_READ / 2);
    slow.observed(Duration::from_millis(470));
    assert_eq!(slow.bytes(), MAX_READ / 2);
    slow.observed(Duration::from_millis(80));
    slow.observed(Duration::from_millis(80));
    assert_eq!(slow.bytes(), MAX_READ);

    let mut fixed = Window::Opening;
    fixed.observed(Duration::from_millis(600));
    assert_eq!(fixed.bytes(), MAX_READ / 2);
    fixed.observed(Duration::from_millis(610));
    assert_eq!(fixed.bytes(), MAX_READ);
    fixed.observed(Duration::from_millis(600));
    assert_eq!(fixed.bytes(), MAX_READ);
}

#[test]
fn completed_preview_follows_throughput_in_whole_packets() {
    let mut window = Window::Opening;
    let packet = MAX_READ / 4;
    window.observed(Duration::from_millis(45));
    for (rate, target) in [(320, 1), (768, 3), (512, 2), (3200, 4), (64, 1)] {
        for _ in 0..4 {
            let bytes = window.bytes();
            assert!((packet..=MAX_READ).contains(&bytes));
            assert_eq!(bytes % packet, 0);
            window.observed(Duration::from_millis(bytes as u64 * 1000 / (1024 * rate)));
        }
        assert_eq!(window.bytes(), packet * target);
    }
}

#[test]
fn an_interruption_resets_the_preview_and_one_fast_reply_cannot_grow_it() {
    let mut window = Window::Opening;
    window.observed(Duration::ZERO);
    window.observed(Duration::from_millis(10));
    window.observed(Duration::from_secs(7));
    assert_eq!(window.bytes(), MAX_READ / 4);
    window.observed(Duration::ZERO);
    assert_eq!(window.bytes(), MAX_READ / 4);
    window.observed(Duration::from_millis(430));
    assert_eq!(window.bytes(), MAX_READ / 4);
    window.observed(Duration::ZERO);
    window.observed(Duration::ZERO);
    assert_eq!(window.bytes(), MAX_READ);
}
