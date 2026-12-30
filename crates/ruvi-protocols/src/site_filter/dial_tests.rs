use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use super::{
    ATTEMPT_DELAY, DEFAULT_POLICY, DialPolicy, MAX_CANDIDATES, public_candidates, race_connect,
};

fn addr_v4(a: u8, b: u8, c: u8, d: u8) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(a, b, c, d)), 443)
}

fn addr_v6(s0: u16, s1: u16, s7: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V6(Ipv6Addr::new(s0, s1, 0, 0, 0, 0, 0, s7)), 443)
}

#[test]
fn public_candidates_interleaves_families_filters_private_and_deduplicates() {
    let input = [
        // Private and loopback addresses must be skipped via `is_public`.
        addr_v4(127, 0, 0, 1),
        addr_v4(10, 0, 0, 1),
        addr_v4(192, 168, 1, 1),
        SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 443),
        addr_v6(0xfe80, 0, 1),
        // Mixed public IPv6 and IPv4 with duplicates.
        addr_v6(0x2606, 0x4700, 1),
        addr_v6(0x2606, 0x4700, 1),
        addr_v6(0x2606, 0x4700, 2),
        addr_v4(93, 184, 216, 34),
        addr_v4(93, 184, 216, 34),
        addr_v4(1, 1, 1, 1),
        addr_v6(0x2606, 0x4700, 3),
    ];

    let ordered = public_candidates(input, MAX_CANDIDATES);
    assert_eq!(
        ordered,
        vec![
            addr_v6(0x2606, 0x4700, 1),
            addr_v4(93, 184, 216, 34),
            addr_v6(0x2606, 0x4700, 2),
            addr_v4(1, 1, 1, 1),
            addr_v6(0x2606, 0x4700, 3),
        ]
    );
}

#[test]
fn public_candidates_starts_with_ipv4_when_ipv4_is_first_and_caps_after_interleaving() {
    let mut input = Vec::new();
    for i in 1..=6 {
        input.push(addr_v4(93, 184, 216, i));
    }
    for i in 1_u16..=6 {
        input.push(addr_v6(0x2606, 0x4700, i));
    }

    let ordered = public_candidates(input, MAX_CANDIDATES);
    assert_eq!(ordered.len(), MAX_CANDIDATES);
    assert_eq!(
        ordered,
        vec![
            addr_v4(93, 184, 216, 1),
            addr_v6(0x2606, 0x4700, 1),
            addr_v4(93, 184, 216, 2),
            addr_v6(0x2606, 0x4700, 2),
            addr_v4(93, 184, 216, 3),
            addr_v6(0x2606, 0x4700, 3),
            addr_v4(93, 184, 216, 4),
            addr_v6(0x2606, 0x4700, 4),
        ]
    );
}

#[test]
fn no_public_addresses_returns_addr_not_available() {
    let input = [
        addr_v4(127, 0, 0, 1),
        addr_v4(192, 168, 0, 1),
        SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 443),
    ];
    let candidates = public_candidates(input, MAX_CANDIDATES);
    assert_eq!(candidates, []);

    let error = race_connect(&candidates, DEFAULT_POLICY, TcpStream::connect_timeout).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AddrNotAvailable);
}

#[test]
fn blackholed_first_address_fails_over_to_reachable_listener_under_one_second() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let reachable = listener.local_addr().unwrap();
    let accept = thread::spawn(move || listener.accept());

    let blackholed = addr_v6(0x2606, 0x4700, 1);
    let policy = DialPolicy {
        total_timeout: Duration::from_secs(10),
        attempt_delay: ATTEMPT_DELAY,
        per_attempt_timeout: Duration::from_secs(5),
        max_concurrent: 4,
    };

    let started = Instant::now();
    let stream = race_connect(&[blackholed, reachable], policy, move |addr, timeout| {
        if *addr == blackholed {
            thread::sleep(timeout.min(Duration::from_secs(2)));
            return Err(io::Error::from(io::ErrorKind::TimedOut));
        }
        TcpStream::connect_timeout(addr, timeout)
    })
    .unwrap();
    let elapsed = started.elapsed();

    assert_eq!(stream.peer_addr().unwrap(), reachable);
    assert!(
        elapsed < Duration::from_secs(1),
        "expected failover in under 1s, took {elapsed:?}"
    );
    assert!(
        elapsed >= Duration::from_millis(200),
        "expected stagger before second attempt, took {elapsed:?}"
    );
    drop(stream);
    assert!(accept.join().unwrap().is_ok());
}

#[test]
fn immediate_refusal_starts_next_address_without_waiting_for_stagger() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let reachable = listener.local_addr().unwrap();
    let accept = thread::spawn(move || listener.accept());

    let refused = addr_v4(93, 184, 216, 1);
    let policy = DialPolicy {
        total_timeout: Duration::from_secs(5),
        attempt_delay: ATTEMPT_DELAY,
        per_attempt_timeout: Duration::from_secs(5),
        max_concurrent: 4,
    };

    let started = Instant::now();
    let stream = race_connect(&[refused, reachable], policy, move |addr, timeout| {
        if *addr == refused {
            return Err(io::Error::from(io::ErrorKind::ConnectionRefused));
        }
        TcpStream::connect_timeout(addr, timeout)
    })
    .unwrap();
    let elapsed = started.elapsed();

    assert_eq!(stream.peer_addr().unwrap(), reachable);
    assert!(
        elapsed < Duration::from_millis(200),
        "expected immediate failover without 250ms stagger, took {elapsed:?}"
    );
    drop(stream);
    assert!(accept.join().unwrap().is_ok());
}

#[test]
fn unreachable_addresses_fail_within_total_dial_budget_and_cap_concurrency() {
    let candidates = [
        addr_v6(0x2606, 0x4700, 1),
        addr_v4(93, 184, 216, 1),
        addr_v6(0x2606, 0x4700, 2),
        addr_v4(93, 184, 216, 2),
        addr_v6(0x2606, 0x4700, 3),
        addr_v4(93, 184, 216, 3),
    ];
    let policy = DialPolicy {
        total_timeout: Duration::from_millis(450),
        attempt_delay: Duration::from_millis(50),
        per_attempt_timeout: Duration::from_secs(5),
        max_concurrent: 3,
    };

    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let active_clone = Arc::clone(&active);
    let peak_clone = Arc::clone(&peak);

    let started = Instant::now();
    let error = race_connect(&candidates, policy, move |_addr, timeout| {
        let current = active_clone.fetch_add(1, Ordering::AcqRel) + 1;
        peak_clone.fetch_max(current, Ordering::AcqRel);
        thread::sleep(timeout);
        active_clone.fetch_sub(1, Ordering::AcqRel);
        Err(io::Error::from(io::ErrorKind::TimedOut))
    })
    .unwrap_err();
    let elapsed = started.elapsed();

    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(
        elapsed < Duration::from_millis(900),
        "expected failure within total budget (~450ms), took {elapsed:?}"
    );
    assert!(
        peak.load(Ordering::Acquire) <= policy.max_concurrent,
        "peak concurrent attempts {} exceeded cap {}",
        peak.load(Ordering::Acquire),
        policy.max_concurrent
    );
}

#[test]
fn all_failed_attempts_return_last_io_error() {
    let first = addr_v6(0x2606, 0x4700, 1);
    let second = addr_v4(93, 184, 216, 1);
    let error = race_connect(&[first, second], DEFAULT_POLICY, move |addr, _timeout| {
        if *addr == first {
            Err(io::Error::from(io::ErrorKind::HostUnreachable))
        } else {
            Err(io::Error::from(io::ErrorKind::ConnectionRefused))
        }
    })
    .unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::ConnectionRefused);
}
