//! Which addresses are this machine's or a private network's, for the clients that must tell. By
//! itself, so that `proofs/` can compile it too.

use std::net::IpAddr;

/// Whether `ip` is this machine's or a private network's: loopback, private, link-local,
/// unique-local, or an IPv4 one of these written as IPv6 (`::ffff:192.168.1.10`).
pub fn local(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

/// Whether `ip` is off limits to what an outside answer names: [`local`], shared address space
/// (100.64.0.0/10) or unspecified, also when mapped into IPv6.
pub fn off_limits(ip: IpAddr) -> bool {
    let ip = ip.to_canonical();
    let shared = match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            a == 100 && b & 0xc0 == 64
        }
        IpAddr::V6(_) => false,
    };
    local(ip) || ip.is_unspecified() || shared
}
