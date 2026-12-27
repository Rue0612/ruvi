//! Who crowds the sockets of a service. The rest is in `tests/services.rs`.

use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};

use ruvi_protocols::service_sandbox::namespace_of;

use super::*;
use crate::service::tests::needs::{Need, available};

const THREADS: usize = 8;
/// Far more than it takes, and far less than for ever.
const LIMIT: Duration = Duration::from_secs(10);

/// Runs `take` while programs connect without end, and gives its result.
fn in_a_crowd<T: Send + 'static>(
    take: impl FnOnce(&UnixListener) -> T + Send + 'static,
) -> Option<T> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s");
    let listener = listen(&path).unwrap();
    let over = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| {
                while !over.load(Ordering::Relaxed) {
                    // Not one that waits for room: this test would wait too.
                    let _ = crate::services_process::window::open_socket(&path);
                }
            });
        }
        std::thread::sleep(Duration::from_millis(50));
        let (done, result) = mpsc::channel();
        std::thread::spawn(move || done.send(take(&listener)));
        let result = result.recv_timeout(LIMIT).ok();
        over.store(true, Ordering::Relaxed);
        result
    })
}

/// Why: a removal, the 90 seconds and the end of the service are seen by the
/// thread that takes the connections.
#[test]
fn a_crowd_does_not_keep_the_service_from_its_end() {
    if !available(&[Need::UnixSocket]) {
        return;
    }
    let refused = in_a_crowd(|listener| arrivals(listener, None).len());
    assert_eq!(refused, Some(0));

    let own = Guests::Of(namespace_of(std::process::id()).unwrap());
    let last = in_a_crowd(move |listener| last_arrivals(listener, own).len());
    assert!(last.is_some_and(|last| last > 0), "{last:?}");
}

/// Why: a window that connected just before the end still gets its service.
#[test]
fn the_last_ones_are_taken_and_nobody_after_them() {
    if !available(&[Need::UnixSocket]) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s");
    let listener = listen(&path).unwrap();
    let _windows = [(); 3].map(|()| UnixStream::connect(&path).unwrap());
    let own = Guests::Of(namespace_of(std::process::id()).unwrap());
    assert_eq!(last_arrivals(&listener, own).len(), 3);
    assert!(UnixStream::connect(&path).is_err());
}
