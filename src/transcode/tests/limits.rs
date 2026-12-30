//! How many runs there may be, and how many of them converting on the processor.

use super::*;

#[tokio::test]
async fn converting_on_the_processor_has_a_limit_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let clip = crate::probe::testing::make_long_clip(dir.path(), 20);
    let t = Transcoder::new(
        "ffmpeg".into(),
        Hardware::Software,
        dir.path().join("transcode"),
        4,
    );
    assert_eq!(t.limits(), (4, 4), "as many as there may be, unless told");
    t.on_processor_at_most(9);
    assert_eq!(t.limits(), (4, 4), "never more than there may be");
    t.on_processor_at_most(1);
    assert_eq!(t.limits(), (4, 1));

    let convert = Plan {
        duration: 20.0,
        ..real_plan(&clip)
    };
    let copy = Plan {
        codec: VideoCodec::Copy,
        keyframes: Some(Arc::new(Keyframes {
            starts: vec![0.0],
            seek_past: 0.0,
            audio_from: Vec::new(),
        })),
        ..convert.clone()
    };
    let start = |session: &[u8], plan: &Plan| {
        let mut running = t.running.lock().unwrap();
        t.start(&mut running, session, plan, 0, false)
    };
    let quiet = |session: &[u8]| {
        let mut running = t.running.lock().unwrap();
        running.get_mut(session).unwrap().last_request = Instant::now() - TAKE_OVER_AFTER;
    };
    start(b"one", &convert).unwrap();
    assert!(matches!(start(b"two", &convert), Err(TranscodeError::Busy)));
    // Seeking starts a viewer's own run again, in the place it had.
    start(b"one", &convert).unwrap();
    // Copying the picture takes next to nothing, so it isn't held to it.
    start(b"copied", &copy).unwrap();
    start(b"copied too", &copy).unwrap();

    // One left alone gives up its place, but not to make room among other kinds.
    quiet(b"copied");
    assert!(matches!(start(b"two", &convert), Err(TranscodeError::Busy)));
    quiet(b"one");
    start(b"two", &convert).unwrap();
    assert_eq!(t.running_start(b"one"), None, "it gave up its place");
    assert_eq!(t.running_start(b"copied"), Some(0));
    assert_eq!(t.running_count(), 3);
}

#[tokio::test]
async fn nobody_loses_their_place_to_a_conversion_thats_then_refused() {
    let dir = tempfile::tempdir().unwrap();
    let clip = crate::probe::testing::make_long_clip(dir.path(), 20);
    let t = Transcoder::new(
        "ffmpeg".into(),
        Hardware::Software,
        dir.path().join("transcode"),
        2,
    );
    t.on_processor_at_most(1);
    let convert = Plan {
        duration: 20.0,
        ..real_plan(&clip)
    };
    let copy = Plan {
        codec: VideoCodec::Copy,
        keyframes: Some(Arc::new(Keyframes {
            starts: vec![0.0],
            seek_past: 0.0,
            audio_from: Vec::new(),
        })),
        ..convert.clone()
    };
    let mut running = t.running.lock().unwrap();
    t.start(&mut running, b"one", &convert, 0, false).unwrap();
    t.start(&mut running, b"copied", &copy, 0, false).unwrap();
    // Every place is taken, and the paused copy could give up its own; but the processor is
    // busy with someone watching, so a second conversion can't start anyway.
    running.get_mut(b"copied".as_slice()).unwrap().last_request = Instant::now() - TAKE_OVER_AFTER;
    let refused = t.start(&mut running, b"two", &convert, 0, false);
    assert!(matches!(refused, Err(TranscodeError::Busy)));
    assert!(running.contains_key(b"copied".as_slice()));
}
