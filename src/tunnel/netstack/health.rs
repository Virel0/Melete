//! How each peer's packets fare, for the admins' tunnel page: the packets with data the stack
//! sent it, those of them it had to send again because the peer didn't acknowledge them in
//! time, mostly lost on the peer's own Wi-Fi or mobile link, and the packets from it Melete
//! dropped for being behind. Counted from when the peer was added or Melete started, and
//! forgotten with the peer.

use std::collections::HashMap;
use std::sync::MutexGuard;

use super::*;

/// A peer's packets, as [`Health`] counts them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Packets {
    /// Packets with data sent to it, those sent again included.
    pub sent: u64,
    /// Of those, the ones sent again.
    pub resent: u64,
    /// Packets from it dropped before the stack, for Melete being behind.
    pub dropped: u64,
}

/// Every peer's [`Packets`], counted by the stack and by WireGuard's side of it, read by the
/// tunnel page without waiting on either.
#[derive(Default)]
pub struct Health(Mutex<HashMap<Ipv4Addr, Packets>>);

impl Health {
    /// The packets of the peer at `address`.
    pub fn of(&self, address: Ipv4Addr) -> Packets {
        self.lock().get(&address).copied().unwrap_or_default()
    }

    /// Counts `packet`, from a peer, as dropped.
    pub fn dropped(&self, packet: &[u8]) {
        if let Ok(ip) = Ipv4Packet::new_checked(packet) {
            self.lock().entry(ip.src_addr()).or_default().dropped += 1;
        }
    }

    pub(super) fn forget(&self, address: Ipv4Addr) {
        self.lock().remove(&address);
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<Ipv4Addr, Packets>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// How far the stack has got sending on one connection: where its next new byte starts.
struct Flow {
    to: Ipv4Addr,
    port: u16,
    next: u32,
}

/// The stack's side of [`Health`]: what it hands WireGuard, connection by connection.
#[derive(Default)]
pub(super) struct Tally {
    pub(super) health: Arc<Health>,
    flows: Vec<Flow>,
}

impl Tally {
    /// Counts a packet handed to WireGuard: one with data from before where its connection
    /// had got to is sent again.
    pub(super) fn sent(&mut self, packet: &[u8]) {
        let Ok(ip) = Ipv4Packet::new_checked(packet) else {
            return;
        };
        let Ok(tcp) = TcpPacket::new_checked(ip.payload()) else {
            return;
        };
        let (to, port) = (ip.dst_addr(), tcp.dst_port());
        let seq = tcp.seq_number().0.cast_unsigned();
        let at = self.flows.iter().position(|f| f.to == to && f.port == port);
        // A connection's start, and its end: what came before on the port is done with.
        if tcp.syn() || tcp.rst() {
            if let Some(i) = at {
                self.flows.swap_remove(i);
            }
            if tcp.syn() {
                let next = seq.wrapping_add(1);
                self.flows.push(Flow { to, port, next });
            }
            return;
        }
        let data = tcp.payload();
        let Ok(len) = u32::try_from(data.len()) else {
            return;
        };
        if len == 0 {
            return;
        }
        let end = seq.wrapping_add(len);
        let again = match at {
            // smoltcp's keep-alive: a byte from just before where it's got to, not sent again.
            Some(i) if data == [0] && seq == self.flows[i].next.wrapping_sub(1) => return,
            Some(i) => {
                let flow = &mut self.flows[i];
                let again = before(seq, flow.next);
                if before(flow.next, end) {
                    flow.next = end;
                }
                again
            }
            None => {
                self.flows.push(Flow {
                    to,
                    port,
                    next: end,
                });
                false
            }
        };
        let mut health = self.health.lock();
        let packets = health.entry(to).or_default();
        packets.sent += 1;
        packets.resent += u64::from(again);
    }

    /// Lets go of the connections not among `live`, by peer address and port.
    pub(super) fn keep(&mut self, live: &[(Ipv4Addr, u16)]) {
        self.flows.retain(|f| live.contains(&(f.to, f.port)));
    }
}

/// Whether sequence number `a` comes before `b`, as they wrap around.
fn before(a: u32, b: u32) -> bool {
    a.wrapping_sub(b).cast_signed() < 0
}
