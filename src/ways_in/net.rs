//! An address or a range of them, and whether an address is in it. By itself, so that
//! `proofs/` can compile it too.

use std::net::IpAddr;

/// An address, or a range of them: "192.168.0.0/24", "10.20.0.1", "fd00::/8".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Net {
    pub(super) addr: IpAddr,
    pub(super) prefix: u8,
}

impl Net {
    /// An address or a range, as an admin writes it.
    ///
    /// # Errors
    /// What's wrong with `text`, worded for the admin who wrote it.
    pub fn parse(text: &str) -> Result<Net, String> {
        let (addr, prefix) = match text.split_once('/') {
            Some((addr, prefix)) => (addr, Some(prefix)),
            None => (text, None),
        };
        let addr: IpAddr = addr
            .parse()
            .map_err(|_| format!("{text:?} isn't an address or a range like 192.168.0.0/24"))?;
        let most = if addr.is_ipv4() { 32 } else { 128 };
        let prefix =
            match prefix {
                None => most,
                Some(p) => p.parse::<u8>().ok().filter(|p| *p <= most).ok_or_else(|| {
                    format!("{text:?} has a range size that doesn't fit its address")
                })?,
            };
        Ok(Net { addr, prefix })
    }

    /// Whether `ip` is in the range. An IPv4 address written as IPv6 counts as IPv4.
    pub fn contains(&self, ip: IpAddr) -> bool {
        let bits = |a: IpAddr| -> u128 {
            match a {
                IpAddr::V4(v4) => u128::from(u32::from(v4)),
                IpAddr::V6(v6) => u128::from(v6),
            }
        };
        let ip = ip.to_canonical();
        if ip.is_ipv4() != self.addr.is_ipv4() {
            return false;
        }
        let width = if ip.is_ipv4() { 32 } else { 128 };
        if self.prefix == 0 {
            return true;
        }
        let shift = width - u32::from(self.prefix);
        (bits(ip) >> shift) == (bits(self.addr) >> shift)
    }
}
