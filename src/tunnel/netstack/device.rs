//! The stack's packets in and out, as smoltcp's device: two queues, the outgoing one bounded at
//! [`QUEUE`], past which smoltcp holds what it would send.

use smoltcp::phy::{Device, DeviceCapabilities, Medium, RxToken, TxToken};

use super::*;

/// Packets in and out of the stack, as smoltcp's device.
#[derive(Default)]
pub(in crate::tunnel) struct Queues {
    pub(in crate::tunnel) incoming: VecDeque<Vec<u8>>,
    pub(in crate::tunnel) outgoing: VecDeque<Vec<u8>>,
}

pub(in crate::tunnel) struct Incoming(Vec<u8>);
pub(in crate::tunnel) struct Outgoing<'a>(&'a mut VecDeque<Vec<u8>>);

impl RxToken for Incoming {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
        f(&self.0)
    }
}

impl TxToken for Outgoing<'_> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        let mut packet = vec![0; len];
        let result = f(&mut packet);
        self.0.push_back(packet);
        result
    }
}

impl Device for Queues {
    type RxToken<'a> = Incoming;
    type TxToken<'a> = Outgoing<'a>;

    fn receive(&mut self, _now: Instant) -> Option<(Incoming, Outgoing<'_>)> {
        // A packet taken may be answered at once, so none is taken without room for the answer.
        let packet = (self.outgoing.len() < QUEUE).then(|| self.incoming.pop_front())??;
        Some((Incoming(packet), Outgoing(&mut self.outgoing)))
    }

    fn transmit(&mut self, _now: Instant) -> Option<Outgoing<'_>> {
        (self.outgoing.len() < QUEUE).then_some(Outgoing(&mut self.outgoing))
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut caps = DeviceCapabilities::default();
        caps.medium = Medium::Ip;
        caps.max_transmission_unit = usize::from(MTU);
        caps
    }
}
