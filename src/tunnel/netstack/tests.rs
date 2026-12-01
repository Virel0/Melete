//! The stack on its own, fed hand-made TCP segments as a peer's tunnel would send them.

use smoltcp::phy::ChecksumCapabilities;
use smoltcp::wire::{Ipv4Repr, TcpControl, TcpRepr, TcpSeqNumber};
use tokio::io::AsyncWriteExt;

use super::*;

const OWN: Ipv4Addr = Ipv4Addr::new(10, 73, 0, 1);
const GREEDY: Ipv4Addr = Ipv4Addr::new(10, 73, 0, 2);
const OTHER: Ipv4Addr = Ipv4Addr::new(10, 73, 0, 3);

/// A segment from `from`'s `port` to the HTTP server.
fn segment(
    from: Ipv4Addr,
    port: u16,
    control: TcpControl,
    numbers: (u32, Option<u32>),
    payload: &[u8],
) -> Vec<u8> {
    build((from, OWN), (port, PORT), control, numbers, payload)
}

/// A segment between the addresses and ports given, from and to.
fn build(
    (from, to): (Ipv4Addr, Ipv4Addr),
    (src_port, dst_port): (u16, u16),
    control: TcpControl,
    (seq, ack): (u32, Option<u32>),
    payload: &[u8],
) -> Vec<u8> {
    let tcp = TcpRepr {
        src_port,
        dst_port,
        control,
        seq_number: TcpSeqNumber(seq.cast_signed()),
        ack_number: ack.map(|a| TcpSeqNumber(a.cast_signed())),
        window_len: 65535,
        window_scale: None,
        max_seg_size: None,
        sack_permitted: false,
        sack_ranges: [None; 3],
        timestamp: None,
        payload,
    };
    let ip = Ipv4Repr {
        src_addr: from,
        dst_addr: to,
        next_header: IpProtocol::Tcp,
        payload_len: tcp.buffer_len(),
        hop_limit: 64,
    };
    let mut packet = vec![0; ip.buffer_len() + tcp.buffer_len()];
    let caps = ChecksumCapabilities::default();
    let mut ip_packet = Ipv4Packet::new_unchecked(&mut packet);
    ip.emit(&mut ip_packet, &caps);
    tcp.emit(
        &mut TcpPacket::new_unchecked(ip_packet.payload_mut()),
        &IpAddress::Ipv4(from),
        &IpAddress::Ipv4(to),
        &caps,
    );
    packet
}

fn syn(from: Ipv4Addr, port: u16) -> Vec<u8> {
    segment(from, port, TcpControl::Syn, (100, None), &[])
}

/// What the stack sent back: to whom, at which port, its flags, sequence number and how many
/// bytes it carries.
#[derive(Debug)]
struct Reply {
    to: Ipv4Addr,
    port: u16,
    syn_ack: bool,
    rst: bool,
    seq: u32,
    len: usize,
}

struct Harness {
    to_stack: mpsc::Sender<Vec<u8>>,
    from_stack: mpsc::Receiver<Vec<u8>>,
    accepted: mpsc::Receiver<(Stream, SocketAddr)>,
    health: Arc<Health>,
}

/// What the stack sent: `packet` read as a [`Reply`].
fn reply(packet: &[u8]) -> Reply {
    let ip = Ipv4Packet::new_checked(packet).unwrap();
    let tcp = TcpPacket::new_checked(ip.payload()).unwrap();
    Reply {
        to: ip.dst_addr(),
        port: tcp.dst_port(),
        syn_ack: tcp.syn() && tcp.ack(),
        rst: tcp.rst(),
        seq: tcp.seq_number().0.cast_unsigned(),
        len: tcp.payload().len(),
    }
}

impl Harness {
    fn start() -> Harness {
        Harness::with_room(QUEUE)
    }

    /// The stack, with room for `room` packets in the queue to WireGuard.
    fn with_room(room: usize) -> Harness {
        let (to_stack, from_tunnel) = mpsc::channel(QUEUE);
        let (to_tunnel, from_stack) = mpsc::channel(room);
        let (accepted_tx, accepted) = mpsc::channel(QUEUE);
        let joins = Joins {
            from_tunnel,
            to_tunnel,
            accepted: accepted_tx,
        };
        let health = Arc::new(Health::default());
        let stack = Stack::new(OWN, 24, joins, Arc::new(Forget::default()));
        tokio::spawn(stack.counting(Arc::default(), health.clone()).run());
        Harness {
            to_stack,
            from_stack,
            accepted,
            health,
        }
    }

    /// Sends `packet`, and gives the stack a moment with it.
    async fn send(&self, packet: Vec<u8>) {
        self.to_stack.send(packet).await.unwrap();
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    /// Sends `packets` at once, as one burst the stack reads in one turn.
    async fn send_all(&self, packets: Vec<Vec<u8>>) {
        for packet in packets {
            self.to_stack.try_send(packet).unwrap();
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    /// What the stack has sent back since last asked.
    async fn replies(&mut self) -> Vec<Reply> {
        tokio::time::sleep(Duration::from_millis(50)).await;
        let mut replies = Vec::new();
        while let Ok(packet) = self.from_stack.try_recv() {
            replies.push(reply(&packet));
        }
        replies
    }

    /// The next packet the stack sends, if it comes within `wait`.
    async fn next(&mut self, wait: Duration) -> Option<Reply> {
        let packet = tokio::time::timeout(wait, self.from_stack.recv())
            .await
            .ok()??;
        Some(reply(&packet))
    }

    /// A connection from `from`'s `port`, made and handed to the server: the server's end, and
    /// the sequence number of the first byte it sends.
    async fn connect(&mut self, from: Ipv4Addr, port: u16) -> (Stream, u32) {
        self.send(syn(from, port)).await;
        let replies = self.replies().await;
        let syn_ack = replies
            .iter()
            .find(|r| r.port == port && r.syn_ack)
            .expect("the stack answers");
        let ack = Some(syn_ack.seq.wrapping_add(1));
        self.send(segment(from, port, TcpControl::None, (101, ack), &[]))
            .await;
        let (stream, _) = tokio::time::timeout(Duration::from_secs(2), self.accepted.recv())
            .await
            .expect("handed to the server")
            .unwrap();
        (stream, syn_ack.seq.wrapping_add(1))
    }
}

#[tokio::test]
async fn a_peer_starting_connections_it_never_finishes_leaves_room_for_others() {
    let mut stack = Harness::start();
    // More half-made connections than the stack has sockets, from one peer.
    for port in 0..u16::try_from(MAX_CONNECTIONS + LISTENING + 4).unwrap() {
        stack.send(syn(GREEDY, 1000 + port)).await;
    }
    stack.replies().await;
    stack.send(syn(OTHER, 2000)).await;
    let replies = stack.replies().await;
    assert!(
        replies.iter().any(|r| r.to == OTHER && r.syn_ack),
        "{replies:?}"
    );
}

#[tokio::test]
async fn a_connection_that_has_finished_sending_by_the_time_it_is_made_is_still_answered() {
    let mut stack = Harness::start();
    stack.send(syn(OTHER, 3000)).await;
    let replies = stack.replies().await;
    let syn_ack = replies
        .iter()
        .find(|r| r.syn_ack)
        .expect("the stack answers");
    // The handshake's last step, a request and the end of sending, in one segment.
    let request = b"GET / HTTP/1.1\r\nHost: melete\r\n\r\n";
    let ack = Some(syn_ack.seq.wrapping_add(1));
    stack
        .send(segment(OTHER, 3000, TcpControl::Fin, (101, ack), request))
        .await;
    let (_, from) = tokio::time::timeout(Duration::from_secs(2), stack.accepted.recv())
        .await
        .expect("handed to the server")
        .unwrap();
    assert_eq!(from, SocketAddr::new(OTHER.into(), 3000));
}

#[tokio::test]
async fn a_connection_left_half_made_is_dropped() {
    let mut stack = Harness::start();
    stack.send(syn(GREEDY, 4000)).await;
    assert!(stack.replies().await.iter().any(|r| r.syn_ack));
    tokio::time::sleep(HANDSHAKE + Duration::from_secs(1)).await;
    let replies = stack.replies().await;
    assert!(
        replies.iter().any(|r| r.port == 4000 && r.rst),
        "{replies:?}"
    );
}

#[tokio::test]
async fn a_new_connection_sends_a_few_packets_first_not_its_whole_window() {
    let mut stack = Harness::start();
    let (mut stream, _) = stack.connect(OTHER, 5000).await;
    tokio::spawn(async move { stream.write_all(&[7; 64 * 1024]).await });
    // The peer offers 64 KB and acknowledges none of it: all that goes out is what the stack
    // dares send before hearing back.
    let sent: usize = stack.replies().await.iter().map(|r| r.len).sum();
    assert!(sent > 0, "the answer starts");
    assert!(sent <= 4 * 1024, "{sent} bytes at once");
}

#[tokio::test]
async fn a_burst_of_new_connections_beyond_the_sockets_listening_is_answered() {
    let mut stack = Harness::start();
    // As two devices opening a page at once: more than listen, fewer than each may have.
    let burst = (0..6)
        .flat_map(|port| [syn(GREEDY, 6000 + port), syn(OTHER, 6000 + port)])
        .collect();
    stack.send_all(burst).await;
    let replies = stack.replies().await;
    assert_eq!(
        replies.iter().filter(|r| r.syn_ack).count(),
        12,
        "{replies:?}"
    );
    assert!(!replies.iter().any(|r| r.rst), "{replies:?}");
}

#[tokio::test]
async fn an_answer_waits_for_room_on_the_way_out_instead_of_losing_packets() {
    // WireGuard's queue with room for a few packets: the stack sends faster than it empties.
    let mut stack = Harness::with_room(4);
    let (mut stream, mut next) = stack.connect(OTHER, 7000).await;
    let size = 32 * 1024;
    tokio::spawn(async move { stream.write_all(&vec![7; size]).await });
    let mut got = 0;
    // A packet lost on the way out is sent again only after a second at least: waiting less
    // than that for each, the answer arrives whole only if none was lost.
    while got < size
        && let Some(reply) = stack.next(Duration::from_millis(500)).await
    {
        if reply.len > 0 && reply.seq == next {
            next = next.wrapping_add(u32::try_from(reply.len).unwrap());
            got += reply.len;
            let ack = segment(OTHER, 7000, TcpControl::None, (101, Some(next)), &[]);
            stack.to_stack.send(ack).await.unwrap();
        }
    }
    assert_eq!(got, size);
}

#[tokio::test]
async fn answers_wait_in_a_bounded_queue_while_wireguard_takes_nothing() {
    // WireGuard takes nothing while a peer sends segments for no connection, each of which the
    // stack answers with a reset straight away.
    let mut stack = Harness::with_room(1);
    let sent = 8 * QUEUE;
    for port in 0..u16::try_from(sent).unwrap() {
        let stray = segment(OTHER, 10_000 + port, TcpControl::None, (101, Some(5)), &[]);
        while stack.to_stack.try_send(stray.clone()).is_err() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    // What waited: no more than WireGuard's queue, the stack's own queue on the way out, and
    // the packets still waiting to be read.
    let mut waited = 0;
    while stack.next(Duration::from_millis(200)).await.is_some() {
        waited += 1;
    }
    assert!(waited > 0);
    assert!(waited <= 1 + 3 * QUEUE, "{waited} answers waited");
}

#[tokio::test]
async fn a_packet_the_peer_does_not_acknowledge_in_time_counts_as_sent_again() {
    let mut stack = Harness::start();
    let (mut stream, _) = stack.connect(OTHER, 8000).await;
    tokio::spawn(async move { stream.write_all(&[7; 1000]).await });
    stack.replies().await;
    let first = stack.health.of(OTHER);
    assert!(first.sent > 0 && first.resent == 0, "{first:?}");
    // Never acknowledged, it goes again once smoltcp stops waiting: after a second at least.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let later = stack.health.of(OTHER);
    assert!(later.resent > 0, "{later:?}");
    assert_eq!(later.sent, first.sent + later.resent);
}

#[test]
fn a_keep_alive_is_not_sent_again_and_a_new_connection_on_a_port_starts_afresh() {
    let mut tally = Tally::default();
    let out = |control, seq, payload: &[u8]| {
        build((OWN, OTHER), (PORT, 9000), control, (seq, Some(1)), payload)
    };
    tally.sent(&out(TcpControl::Syn, 1000, &[]));
    tally.sent(&out(TcpControl::None, 1001, &[1; 100]));
    tally.sent(&out(TcpControl::None, 1001, &[1; 100]));
    // smoltcp's keep-alive, once all is acknowledged: the byte before the next.
    tally.sent(&out(TcpControl::None, 1100, &[0]));
    tally.sent(&out(TcpControl::None, 1101, &[1; 100]));
    let counted = Packets {
        sent: 3,
        resent: 1,
        dropped: 0,
    };
    assert_eq!(tally.health.of(OTHER), counted);
    // The port again, for a new connection whose numbers start anywhere.
    tally.sent(&out(TcpControl::Syn, 5, &[]));
    tally.sent(&out(TcpControl::None, 6, &[1; 100]));
    assert_eq!(tally.health.of(OTHER).resent, 1);
    tally.health.dropped(&syn(OTHER, 9001));
    assert_eq!(tally.health.of(OTHER).dropped, 1);
}
