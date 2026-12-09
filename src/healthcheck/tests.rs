use std::net::TcpListener;

use super::*;

/// A server on a free port that answers each connection with `reply`, or never when None.
fn server(reply: Option<&'static [u8]>) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut asked = [0_u8; 512];
            let _ = stream.read(&mut asked);
            match reply {
                Some(reply) => {
                    let _ = stream.write_all(reply);
                }
                // Holds the connection without a word, as a hung server does.
                None => std::thread::sleep(Duration::from_secs(5)),
            }
        }
    });
    addr
}

#[test]
fn a_server_answers_only_with_a_success() {
    let quick = Duration::from_millis(500);
    let up = server(Some(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}"));
    assert!(answers(up, quick));
    let failing = server(Some(b"HTTP/1.1 503 Service Unavailable\r\n\r\n"));
    assert!(!answers(failing, quick));
    let silent = server(None);
    assert!(
        !answers(silent, quick),
        "a connection with no answer is no answer"
    );
    let gone = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap()
    };
    assert!(!answers(gone, quick));
}

#[test]
fn every_address_is_asked_on_the_loopback() {
    let at = |s: &str| s.parse::<SocketAddr>().unwrap();
    assert_eq!(local(at("0.0.0.0:8100")), at("127.0.0.1:8100"));
    assert_eq!(local(at("[::]:8100")), at("[::1]:8100"));
    assert_eq!(local(at("192.168.1.10:9000")), at("192.168.1.10:9000"));
}

#[test]
fn the_watchdog_gives_up_only_after_four_unanswered_in_a_row() {
    let mut watchdog = Watchdog::default();
    for _ in 0..TRIES - 1 {
        assert!(!watchdog.asked(false));
    }
    // One answer starts the count again.
    assert!(!watchdog.asked(true));
    for _ in 0..TRIES - 1 {
        assert!(!watchdog.asked(false));
    }
    assert!(watchdog.asked(false));
}
