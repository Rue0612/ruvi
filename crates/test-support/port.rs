//! A port for a test that has to name one before something listens there. Not
//! a crate: each test target includes this file with `#[path]`.
//!
//! Asking the system for port 0 and closing it again doesn't keep the number:
//! it may go to the next test that asks, or that connects. These ports are
//! below the ones that the system gives out, so only this function hands them
//! out, one each time.

use std::net::{Ipv4Addr, Ipv6Addr, TcpStream};
use std::sync::atomic::{AtomicU32, Ordering};

/// Lower ones are more often a program's own.
const FIRST: u16 = 10_000;
/// Linux's default for the first port it gives out.
const DEFAULT_FIRST_GIVEN: u16 = 32_768;
/// Where one test process starts from the next one, so that two of them
/// running at once don't count through the same ports.
const PER_PROCESS: u32 = 64;

/// The first port that the system gives out by itself.
pub fn first_given() -> u16 {
    std::fs::read_to_string("/proc/sys/net/ipv4/ip_local_port_range")
        .ok()
        .and_then(|range| range.split_whitespace().next()?.parse().ok())
        .unwrap_or(DEFAULT_FIRST_GIVEN)
}

/// A port that nothing listens on and that no other call gets.
pub fn own_port() -> u16 {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let count = u32::from(first_given().saturating_sub(FIRST));
    let start = std::process::id().wrapping_mul(PER_PROCESS);
    for _ in 0..count {
        let step = start.wrapping_add(NEXT.fetch_add(1, Ordering::Relaxed));
        let port = FIRST + u16::try_from(step % count).expect("below the first given port");
        // Why connect: a listener opened to look could still be held by a
        // program that another test is starting just then.
        let in_use = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok()
            || TcpStream::connect((Ipv6Addr::LOCALHOST, port)).is_ok();
        if !in_use {
            return port;
        }
    }
    panic!("no free port between {FIRST} and the ports that the system gives out");
}
