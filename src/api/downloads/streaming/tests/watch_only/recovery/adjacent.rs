//! Repair only after a failed verification, one piece at a time.
use super::*;
use crate::media_source::MAX_READ;
use std::io::{Seek, SeekFrom, Write};

#[derive(PartialEq)]
enum Scenario {
    Arrive,
    Corrupt,
    Revoked,
    Fourth,
}

#[tokio::test]
async fn three_adjacent_late_pieces_can_finish_the_same_response() {
    exercise(Scenario::Arrive).await;
}

#[tokio::test]
async fn a_fourth_gap_cannot_extend_the_retry_run() {
    exercise(Scenario::Fourth).await;
}

#[tokio::test]
async fn a_following_piece_requires_its_own_access_and_digest_checks() {
    exercise(Scenario::Revoked).await;
    exercise(Scenario::Corrupt).await;
}

async fn exercise(scenario: Scenario) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Completed");
    std::fs::create_dir(&root).unwrap();
    let pool = db::open_in_memory().await;
    let (app, fake, server, _, _) = setup(dir.path(), &pool).await;
    let admin = login(&pool, "alice", true).await;
    let count = if scenario == Scenario::Fourth { 5 } else { 4 };
    let data: Vec<_> = (1..=count).flat_map(|i| vec![i as u8; MAX_READ]).collect();
    let torrent = grids::single(&data, "clip.mp4", MAX_READ);
    let hash = publish_torrent(&pool, 7, torrent, false).await;
    let ticket = json_response(request(&app, "POST", START, &admin).await).await;
    let path = format!("{LIST}/{}", ticket["id"].as_str().unwrap());
    let name = place(&root, &fake, &hash, "clip.mp4");
    let mut file = std::fs::File::create(name).unwrap();
    file.set_len(data.len() as u64).unwrap();
    file.write_all(&data[..MAX_READ]).unwrap();
    let mark = |i: usize| {
        let mut f = fake.lock().unwrap();
        let row = f.torrents.get_mut(&hash).unwrap();
        row["files"][0]["size"] = json!(data.len());
        let mut pieces = vec![1; count];
        pieces[..=i].fill(3);
        row["pieces"] = json!(pieces);
    };
    mark(0);
    let files = json_response(call(&app, &path, &admin, None).await).await;
    let watch = format!(
        "/api/v1/watch/{}",
        files["items"][0]["id"].as_str().unwrap()
    );
    let mut events = call(&app, &format!("{watch}/health"), &admin, None)
        .await
        .into_body();
    let logins = server.passwords.lock().unwrap().len();
    let response = call(&app, &watch, &admin, Some("bytes=0-")).await;
    assert_eq!(response.status(), 206);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let mut body = response.into_body();
    let checks = || {
        fake.lock()
            .unwrap()
            .calls
            .iter()
            .filter(|m| *m == "core.get_torrents_status")
            .count()
    };
    let initial = checks();
    let mut position = 0;
    let mut failed = false;
    let mut released = 0;
    while position < data.len() {
        let mut next = std::pin::pin!(body.frame());
        let frame = tokio::select! {
            biased;
            event = events.frame() => {
                assert_eq!(event.unwrap().unwrap().into_data().unwrap(), "data: waiting\n\n");
                released += 1;
                assert_eq!(position, released * MAX_READ);
                let end = position + MAX_READ;
                file.seek(SeekFrom::Start(position as u64)).unwrap();
                file.write_all(&data[position..end]).unwrap();
                if released == 2 {
                    if scenario == Scenario::Revoked {
                        sqlx::query("DELETE FROM tokens").execute(&pool).await.unwrap();
                    } else if scenario == Scenario::Corrupt {
                        file.seek(SeekFrom::Current(-1)).unwrap();
                        file.write_all(&[0]).unwrap();
                    }
                }
                mark(released);
                next.await
            }
            frame = &mut next => frame,
        };
        let Ok(frame) = frame.unwrap() else {
            failed = true;
            break;
        };
        let block = frame.into_data().unwrap();
        assert!(position + block.len() <= (released + 1) * MAX_READ);
        assert_eq!(&data[position..position + block.len()], block.as_ref());
        position += block.len();
    }
    assert_eq!(
        failed,
        scenario != Scenario::Arrive,
        "delivered {position} bytes"
    );
    let (pieces, expected) = match scenario {
        Scenario::Arrive | Scenario::Fourth => (4, 3),
        Scenario::Corrupt => (2, 2),
        Scenario::Revoked => (2, 1),
    };
    assert_eq!(position, pieces * MAX_READ);
    assert_eq!(checks(), initial + expected);
    assert_eq!(server.passwords.lock().unwrap().len(), logins + 1);
    assert!(fake.lock().unwrap().data_removed.is_empty());
    if !failed {
        assert!(body.frame().await.is_none());
    }
}
