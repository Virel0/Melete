//! Which addresses are this machine's or a private network's, for the clients that must tell.

use std::net::IpAddr;

/// Whether `ip` is this machine's or a private network's: loopback, private, link-local,
/// unique-local, or one of the first two mapped into IPv6.
pub fn local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => {
            ip.is_loopback()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
                || ip
                    .to_ipv4_mapped()
                    .is_some_and(|v4| v4.is_loopback() || v4.is_private())
        }
    }
}
