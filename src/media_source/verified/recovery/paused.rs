use super::*;

const SIZE: usize = 16384;
const COUNT: usize = 12;

#[derive(Default)]
struct Primary(Mutex<Vec<usize>>);
impl MediaSource for Primary {
    fn size(&self) -> u64 {
        (SIZE * COUNT) as u64
    }

    fn read_at(&self, offset: u64, len: usize) -> BoxFuture<'_, io::Result<Vec<u8>>> {
        Box::pin(async move {
            let index = offset as usize / SIZE;
            self.0.lock().unwrap().push(index);
            if index == 4 {
                return Ok(vec![4; len]);
            }
            Err(ErrorKind::WouldBlock.into())
        })
    }
}

struct Other;
impl Recovery for Other {
    fn prioritize(&self, _piece: Missing) -> BoxFuture<'_, ()> {
        panic!("a stale map or corrupt donor cannot schedule an available primary piece")
    }

    fn read(&self, pieces: Vec<Missing>) -> BoxFuture<'_, Option<Recovered>> {
        Box::pin(async move {
            assert_eq!(pieces.len(), 1);
            let i = pieces[0].offset as usize / SIZE;
            let mut missing = vec![true; COUNT];
            missing[2] = false;
            let at = if i == 2 {
                Instant::now() - Duration::from_secs(31)
            } else {
                Instant::now()
            };
            let bytes = vec![if i == 4 { 0 } else { i as u8 }; SIZE];
            Some(Recovered {
                bytes,
                gaps: Some(Gaps { at, missing }),
            })
        })
    }
}

fn layout() -> Manifest {
    let mut manifest = super::tests::manifest();
    manifest.size = (SIZE * COUNT) as u64;
    manifest.files[0].size = manifest.size;
    manifest.hashes = (0..COUNT)
        .flat_map(|n| Sha1::digest(vec![n as u8; SIZE]))
        .collect();
    manifest
}

#[test]
fn never_request_an_unbounded_or_private_piece_map() {
    let mut m = layout();
    assert_eq!(m.public_piece_count(), Some(COUNT));
    m.private = true;
    assert_eq!(m.public_piece_count(), None);
    m.private = false;
    m.hashes = vec![0; 20 * 32769].into();
    assert_eq!(m.public_piece_count(), None);
}

#[tokio::test]
async fn advisory_order_expires_and_never_overrides_a_failed_digest() {
    let primary = Arc::new(Primary::default());
    let reader = verify(
        primary.clone(),
        Arc::new(layout()),
        0,
        None,
        Some(Box::new(Other)),
    )
    .unwrap();
    for i in [0, 1, 2, 3, 4, 5, 9, 10, 7] {
        assert_eq!(
            reader.read_at((i * SIZE) as u64, 1).await.unwrap(),
            [i as u8]
        );
    }
    // First read, reported present, expired advice, damaged donor,
    // primary success cleared advice, then two seeks.
    assert_eq!(*primary.0.lock().unwrap(), [0, 2, 3, 4, 5, 9, 7]);
}

type Calls = Arc<Mutex<Vec<(usize, usize)>>>;
struct Grouped(Calls);
impl Recovery for Grouped {
    fn read(&self, pieces: Vec<Missing>) -> BoxFuture<'_, Option<Recovered>> {
        Box::pin(async move {
            let first = pieces[0].offset as usize / SIZE;
            self.0.lock().unwrap().push((first, pieces.len()));
            let mut bytes = Vec::new();
            for piece in &pieces {
                bytes.extend(vec![(piece.offset as usize / SIZE) as u8; SIZE]);
            }
            // A supporting file can differ in just one later piece.
            if first == 1 && pieces.len() > 1 {
                *bytes.last_mut().unwrap() ^= 1;
            }
            let mut missing = vec![true; COUNT];
            missing[6] = false;
            Some(Recovered {
                bytes,
                gaps: Some(Gaps {
                    at: Instant::now(),
                    missing,
                }),
            })
        })
    }
}

#[tokio::test]
async fn reject_corrupt_tail_then_retry_single_and_stop_at_present_or_unrequested_pieces() {
    let primary = Arc::new(Primary::default());
    let calls: Calls = Arc::default();
    let reader = verify(
        primary.clone(),
        Arc::new(layout()),
        0,
        None,
        Some(Box::new(Grouped(Arc::clone(&calls)))),
    )
    .unwrap();
    let expected: Vec<u8> = (0..COUNT).flat_map(|i| vec![i as u8; SIZE]).collect();
    let end = 9 * SIZE + 1;
    assert!(reader.read_at(0, end).await.unwrap() == expected[..end]);
    // The bad group is discarded in full. The second batch ends before
    // the reported present piece. The partial last piece gets its own check.
    assert_eq!(
        *calls.lock().unwrap(),
        [(0, 1), (1, 4), (1, 1), (2, 4), (6, 1), (7, 2), (9, 1)]
    );
    assert_eq!(*primary.0.lock().unwrap(), [0, 6]);
    assert!(reader.read_at(end as u64, SIZE - 1).await.unwrap() == expected[end..10 * SIZE]);
    assert_eq!(calls.lock().unwrap().len(), 7);
}
