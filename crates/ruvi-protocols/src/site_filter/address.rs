//! Whether an address is on the public internet.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// `false` for this machine, the local network and every other range that is
/// not a public site, so a name that resolves there is never connected to.
pub(super) fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => is_public_v6(ip),
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    let shared = a == 100 && (b & 0xc0) == 64;
    let benchmarking = a == 198 && (b & 0xfe) == 18;
    let protocols = a == 192 && b == 0 && c == 0;
    let relay = a == 192 && b == 88 && c == 99;
    // `0.0.0.0/8` is this network; `240.0.0.0/4` is reserved and broadcast.
    !(a == 0
        || a >= 240
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_documentation()
        || shared
        || benchmarking
        || protocols
        || relay)
}

/// Only global unicast (`2000::/3`) passes, so loopback, local, multicast and
/// the ranges that wrap an IPv4 address are refused without listing them.
fn is_public_v6(ip: Ipv6Addr) -> bool {
    let [first, second, ..] = ip.segments();
    let global = (first & 0xe000) == 0x2000;
    // `2001::/23` (Teredo, benchmarking, ORCHID), documentation and 6to4.
    let special = (first == 0x2001 && (second < 0x0200 || second == 0x0db8))
        || first == 0x2002
        || (first == 0x3fff && second < 0x1000);
    global && !special
}

#[cfg(test)]
#[path = "address_tests.rs"]
mod tests;
