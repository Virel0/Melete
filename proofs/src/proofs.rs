//! The proofs. Text and bytes are any of up to a length each proof names; numbers and addresses
//! are any at all.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use crate::{addresses, bencode, net, paths};

fn any_v4() -> Ipv4Addr {
    Ipv4Addr::from(kani::any::<u32>())
}

fn any_v6() -> Ipv6Addr {
    Ipv6Addr::from(kani::any::<u128>())
}

/// Any text of up to `N` ASCII characters, in `room`.
fn any_text<const N: usize>(room: &mut [u8; N]) -> &str {
    *room = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= N);
    kani::assume(room.iter().all(u8::is_ascii));
    // SAFETY: ASCII alone is valid UTF-8.
    unsafe { std::str::from_utf8_unchecked(&room[..len]) }
}

/// `ip` is in the range `start`/`prefix`, worked out here apart from the code under proof.
fn v4_in(ip: Ipv4Addr, start: [u8; 4], prefix: u32) -> bool {
    (u32::from(ip) ^ u32::from_be_bytes(start)) >> (32 - prefix) == 0
}

// ---------- Addresses an outside answer may not name ----------

/// Every IPv4 address of this machine, a private network, link-local or shared space is off
/// limits, and no other is.
#[kani::proof]
fn off_limits_is_exactly_the_private_ipv4_ranges() {
    let ip = any_v4();
    let private = v4_in(ip, [127, 0, 0, 0], 8)
        || v4_in(ip, [10, 0, 0, 0], 8)
        || v4_in(ip, [172, 16, 0, 0], 12)
        || v4_in(ip, [192, 168, 0, 0], 16)
        || v4_in(ip, [169, 254, 0, 0], 16)
        || v4_in(ip, [100, 64, 0, 0], 10)
        || u32::from(ip) == 0;
    assert_eq!(addresses::off_limits(IpAddr::V4(ip)), private);
}

/// The same for IPv6: `::`, `::1`, fc00::/7 and fe80::/10, and IPv4 written as IPv6.
#[kani::proof]
fn off_limits_is_exactly_the_private_ipv6_ranges() {
    let ip = any_v6();
    let bits = u128::from(ip);
    let private = match ip.to_ipv4_mapped() {
        Some(v4) => addresses::off_limits(IpAddr::V4(v4)),
        None => bits <= 1 || bits >> 121 == 0xfc >> 1 || bits >> 118 == 0xfe80 >> 6,
    };
    assert_eq!(addresses::off_limits(IpAddr::V6(ip)), private);
}

/// Writing an IPv4 address as IPv6 doesn't change what it counts as.
#[kani::proof]
fn an_address_counts_the_same_however_its_written() {
    let ip = any_v4();
    let mapped = IpAddr::V6(ip.to_ipv6_mapped());
    assert_eq!(addresses::local(IpAddr::V4(ip)), addresses::local(mapped));
    assert_eq!(
        addresses::off_limits(IpAddr::V4(ip)),
        addresses::off_limits(mapped)
    );
}

// ---------- Which way in a connection comes by ----------

/// A range holds an IPv4 address exactly when the first `prefix` bits agree, also when either
/// is written as IPv6; and never one of the other family.
#[kani::proof]
fn a_range_holds_exactly_the_addresses_that_share_its_bits() {
    let (addr, ip) = (any_v4(), any_v4());
    let prefix: u8 = kani::any();
    kani::assume(prefix <= 32);
    let range = net::Net {
        addr: IpAddr::V4(addr),
        prefix,
    };
    let shared = (u32::from(addr) ^ u32::from(ip)).leading_zeros() >= u32::from(prefix);
    assert_eq!(range.contains(IpAddr::V4(ip)), shared);
    assert_eq!(range.contains(IpAddr::V6(ip.to_ipv6_mapped())), shared);
    let v6 = any_v6();
    kani::assume(v6.to_ipv4_mapped().is_none());
    assert!(!range.contains(IpAddr::V6(v6)));
}

/// The same for IPv6 ranges.
#[kani::proof]
fn an_ipv6_range_holds_exactly_the_addresses_that_share_its_bits() {
    let (addr, ip) = (any_v6(), any_v6());
    let prefix: u8 = kani::any();
    kani::assume(prefix <= 128);
    kani::assume(ip.to_ipv4_mapped().is_none());
    let range = net::Net {
        addr: IpAddr::V6(addr),
        prefix,
    };
    let shared = (u128::from(addr) ^ u128::from(ip)).leading_zeros() >= u32::from(prefix);
    assert_eq!(range.contains(IpAddr::V6(ip)), shared);
    assert!(!range.contains(IpAddr::V4(any_v4())));
}

// ---------- Paths others name ----------

/// Whether a part of `path` that is exactly `odd` begins at `at`.
fn part_at(path: &[u8], at: usize, odd: &[u8]) -> bool {
    let end = at + odd.len();
    (at == 0 || path[at - 1] == b'/')
        && end <= path.len()
        && path[at..end] == *odd
        && (end == path.len() || path[end] == b'/')
}

/// A path climbs exactly when a part of it is "..". Any path of up to 12 characters.
#[kani::proof]
#[kani::unwind(14)]
fn a_path_climbs_exactly_when_a_part_of_it_is_two_dots() {
    let mut room = [0; 12];
    let path = any_text(&mut room);
    let bytes = path.as_bytes();
    let up = (0..=bytes.len()).any(|at| part_at(bytes, at, b".."));
    assert_eq!(paths::climbs(path), up);
}

/// A path is let through as plain exactly when no part of it is empty, "." or "..": so what's
/// let through is relative and stays in the folder it's put after, and nothing else is refused.
/// Any path of up to 12 characters.
#[kani::proof]
#[kani::unwind(14)]
fn a_path_is_plain_exactly_when_every_part_of_it_is_a_name() {
    let mut room = [0; 12];
    let path = any_text(&mut room);
    let bytes = path.as_bytes();
    let odd = (0..=bytes.len())
        .any(|at| part_at(bytes, at, b"") || part_at(bytes, at, b".") || part_at(bytes, at, b".."));
    assert_eq!(paths::plain(path), !odd);
}

// ---------- Reading a .torrent file ----------

/// Any 8 bytes at any place: reading a string never reads past the end or overflows, and what
/// it gives is the bytes just before where it says it ends.
#[kani::proof]
#[kani::unwind(10)]
fn a_torrents_string_stays_inside_the_file() {
    let data: [u8; 8] = kani::any();
    let at: usize = kani::any();
    if let Some((text, end)) = bencode::string(&data, at) {
        assert!(at < end && end <= data.len());
        assert!(text.len() < end - at);
    }
}

/// A length of up to 21 digits, more than any number holds: no overflow, and never past the end.
#[kani::proof]
#[kani::unwind(25)]
fn a_torrents_string_of_any_length_stays_inside_the_file() {
    let data: [u8; 23] = kani::any();
    kani::assume(data[..20].iter().all(u8::is_ascii_digit));
    if let Some((text, end)) = bencode::string(&data, 0) {
        assert!(end <= data.len() && text.len() < end);
    }
}

/// Any 8 bytes at any place: skipping a value ends, never reads past the end, and always moves
/// on, so the loop over a file's keys ends too.
#[kani::proof]
#[kani::unwind(10)]
fn skipping_a_torrents_value_moves_on_and_stays_inside_the_file() {
    let data: [u8; 8] = kani::any();
    let at: usize = kani::any();
    if let Some(end) = bencode::skip(&data, at) {
        assert!(at < end && end <= data.len());
    }
}
