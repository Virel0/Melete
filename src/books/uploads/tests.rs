use super::*;

fn waiting(uploads: &Arc<Uploads>, folder: &Path) -> String {
    let mut place = uploads.place(1, folder).unwrap().unwrap();
    std::fs::write(&place.path, b"x").unwrap();
    let seen = Seen {
        id: place.id.clone(),
        kind: "book",
        format: "epub",
        size: 1,
        title: None,
        author: None,
        series: None,
        volume: None,
    };
    let one = (seen, Instant::now());
    uploads.lock().get_mut(&place.id).unwrap().seen = Some(one);
    place.kept = true;
    place.id.clone()
}

#[test]
fn a_file_nobody_adds_and_what_a_restart_left_are_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let uploads = Arc::new(Uploads::default());
    let kept = waiting(&uploads, dir.path());
    std::fs::write(dir.path().join("left"), b"x").unwrap();
    // One still being received isn't given up on, however long it takes.
    let receiving = uploads.place(1, dir.path()).unwrap().unwrap();
    std::fs::write(&receiving.path, b"x").unwrap();

    uploads.sweep(dir.path());
    assert!(!dir.path().join("left").exists());
    assert!(dir.path().join(&kept).exists() && receiving.path.exists());

    uploads.sweep_at(dir.path(), Instant::now() + KEPT_FOR);
    assert!(!dir.path().join(&kept).exists());
    assert!(receiving.path.exists());

    // Its sender went away.
    let path = receiving.path.clone();
    drop(receiving);
    assert!(!path.exists() && uploads.lock().is_empty());
}

#[test]
fn one_request_adds_a_file_at_a_time_and_it_waits_again_when_it_couldnt() {
    let dir = tempfile::tempdir().unwrap();
    let uploads = Arc::new(Uploads::default());
    let id = waiting(&uploads, dir.path());
    assert!(uploads.claim(dir.path(), 2, &id).is_none(), "not theirs");
    let claim = uploads.claim(dir.path(), 1, &id).unwrap();
    assert!(uploads.claim(dir.path(), 1, &id).is_none());
    assert!(!uploads.drop_one(dir.path(), 1, &id));
    uploads.sweep_at(dir.path(), Instant::now() + KEPT_FOR);
    assert!(claim.path.exists());
    drop(claim);
    let mut claim = uploads.claim(dir.path(), 1, &id).unwrap();
    claim.added = true;
    drop(claim);
    assert!(!dir.path().join(&id).exists());
    assert!(uploads.claim(dir.path(), 1, &id).is_none());
}

#[test]
fn one_person_has_a_few_waiting_at_most() {
    let dir = tempfile::tempdir().unwrap();
    let uploads = Arc::new(Uploads::default());
    let held: Vec<_> = (0..MOST_WAITING)
        .map(|_| uploads.place(1, dir.path()).unwrap().unwrap())
        .collect();
    assert!(uploads.place(1, dir.path()).unwrap().is_none());
    assert!(uploads.place(2, dir.path()).unwrap().is_some());
    drop(held);
    assert!(uploads.place(1, dir.path()).unwrap().is_some());
}
