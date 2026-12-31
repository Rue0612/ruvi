//! Staggered Happy Eyeballs dialing with a shared total timeout budget.

use std::io;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use ruvi_core::site::Site;

use super::address::is_public;

const HTTPS_PORT: u16 = 443;
/// Total dial budget shared across all attempts for one request.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// Delay before starting the next address when the previous one has not failed.
const ATTEMPT_DELAY: Duration = Duration::from_millis(250);
/// Upper bound for any single attempt so losing threads exit promptly.
const PER_ATTEMPT_TIMEOUT: Duration = Duration::from_secs(10);
/// Maximum concurrent in-flight dial threads per request.
const MAX_CONCURRENT_ATTEMPTS: usize = 4;
/// Maximum public candidate addresses considered per request.
const MAX_CANDIDATES: usize = 8;

#[derive(Clone, Copy, Debug)]
struct DialPolicy {
    total_timeout: Duration,
    attempt_delay: Duration,
    per_attempt_timeout: Duration,
    max_concurrent: usize,
}

const DEFAULT_POLICY: DialPolicy = DialPolicy {
    total_timeout: CONNECT_TIMEOUT,
    attempt_delay: ATTEMPT_DELAY,
    per_attempt_timeout: PER_ATTEMPT_TIMEOUT,
    max_concurrent: MAX_CONCURRENT_ATTEMPTS,
};

/// Connects to a public address of `site` on port 443 using staggered Happy
/// Eyeballs dialing within [`CONNECT_TIMEOUT`]. Every address is checked with
/// [`is_public`] before connecting, with no second DNS lookup.
pub(super) fn dial_public(site: &Site) -> io::Result<TcpStream> {
    let resolved = (site.as_str(), HTTPS_PORT).to_socket_addrs()?;
    let candidates = public_candidates(resolved, MAX_CANDIDATES);
    race_connect(&candidates, DEFAULT_POLICY, TcpStream::connect_timeout)
}

/// Filters `addrs` through [`is_public`], deduplicates them, interleaves IPv6
/// and IPv4 so the second entry uses the alternate family when both exist, and
/// caps the result at `max_candidates`.
fn public_candidates(
    addrs: impl IntoIterator<Item = SocketAddr>,
    max_candidates: usize,
) -> Vec<SocketAddr> {
    let mut v6 = Vec::new();
    let mut v4 = Vec::new();
    let mut first_is_v6 = None;

    for addr in addrs {
        if !is_public(addr.ip()) {
            continue;
        }
        if first_is_v6.is_none() {
            first_is_v6 = Some(addr.is_ipv6());
        }
        let bucket = if addr.is_ipv6() { &mut v6 } else { &mut v4 };
        if !bucket.contains(&addr) {
            bucket.push(addr);
        }
    }

    let (primary, secondary) = if first_is_v6.unwrap_or(true) {
        (v6, v4)
    } else {
        (v4, v6)
    };
    let mut primary = primary.into_iter();
    let mut secondary = secondary.into_iter();
    let mut interleaved = Vec::with_capacity(max_candidates);

    while interleaved.len() < max_candidates {
        let mut pushed = false;
        if let Some(addr) = primary.next() {
            interleaved.push(addr);
            pushed = true;
        }
        if interleaved.len() < max_candidates
            && let Some(addr) = secondary.next()
        {
            interleaved.push(addr);
            pushed = true;
        }
        if !pushed {
            break;
        }
    }
    interleaved
}

fn race_connect<F>(
    candidates: &[SocketAddr],
    policy: DialPolicy,
    connect: F,
) -> io::Result<TcpStream>
where
    F: Fn(&SocketAddr, Duration) -> io::Result<TcpStream> + Send + Sync + 'static,
{
    match candidates {
        [] => return Err(io::Error::from(io::ErrorKind::AddrNotAvailable)),
        [only] => return connect(only, policy.total_timeout),
        _ => {}
    }

    let deadline = Instant::now() + policy.total_timeout;
    let max_concurrent = policy.max_concurrent.max(1);
    let connect = Arc::new(connect);
    let (tx, rx) = mpsc::channel();
    let mut next_idx = 0;
    let mut in_flight = 0;
    let mut next_launch: Option<Instant> = None;
    let mut last_error: Option<io::Error> = None;

    loop {
        let now = Instant::now();
        if now >= deadline {
            return Err(last_error.unwrap_or_else(|| io::Error::from(io::ErrorKind::TimedOut)));
        }

        let can_launch = next_idx < candidates.len() && in_flight < max_concurrent;
        if can_launch && (in_flight == 0 || next_launch.is_none_or(|at| now >= at)) {
            let addr = candidates[next_idx];
            next_idx += 1;
            let timeout = deadline
                .saturating_duration_since(now)
                .min(policy.per_attempt_timeout);
            if spawn_attempt(addr, timeout, &connect, &tx, &mut last_error) {
                in_flight += 1;
                next_launch = Some(Instant::now() + policy.attempt_delay);
            } else {
                next_launch = None;
            }
            continue;
        }

        if in_flight == 0 {
            return Err(
                last_error.unwrap_or_else(|| io::Error::from(io::ErrorKind::AddrNotAvailable))
            );
        }

        let wait_until = if can_launch {
            next_launch.map_or(deadline, |at| deadline.min(at))
        } else {
            deadline
        };
        let wait = wait_until.saturating_duration_since(Instant::now());

        match rx.recv_timeout(wait) {
            Ok(Ok(stream)) => return Ok(stream),
            Ok(Err(error)) => {
                in_flight -= 1;
                last_error = Some(error);
                next_launch = None;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(last_error.unwrap_or_else(|| io::Error::from(io::ErrorKind::TimedOut)));
            }
        }
    }
}

fn spawn_attempt<F>(
    addr: SocketAddr,
    timeout: Duration,
    connect: &Arc<F>,
    tx: &mpsc::Sender<io::Result<TcpStream>>,
    last_error: &mut Option<io::Error>,
) -> bool
where
    F: Fn(&SocketAddr, Duration) -> io::Result<TcpStream> + Send + Sync + 'static,
{
    let connect = Arc::clone(connect);
    let tx = tx.clone();
    match thread::Builder::new()
        .name("site-filter-dial".to_owned())
        .spawn(move || {
            let _ = tx.send(connect(&addr, timeout));
        }) {
        Ok(_) => true,
        Err(error) => {
            *last_error = Some(error);
            false
        }
    }
}

#[cfg(test)]
#[path = "dial_tests.rs"]
mod tests;
