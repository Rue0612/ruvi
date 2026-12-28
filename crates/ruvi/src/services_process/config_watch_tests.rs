use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::*;

fn fast_timing() -> WatchTiming {
    WatchTiming {
        look_every: Duration::from_millis(15),
        look_whole_every: Duration::from_millis(120),
        disk_limit: Duration::from_millis(60),
    }
}

fn wait_until(limit: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    cond()
}

/// Reusable worker runs many healthy calls on one OS thread and spawns a
/// replacement only after a panic or timeout.
#[test]
fn timed_worker_reuses_one_thread_and_recovers_from_panic() {
    let spawns = Arc::new(AtomicUsize::new(0));
    let mut worker = TimedWorker::with_counter("test-worker", Arc::clone(&spawns), |n: u32| {
        assert_ne!(n, 99, "simulated panic");
        n + 1
    });

    for i in 0..20 {
        let reply = worker.call(i, Duration::from_secs(1), || {}, || false);
        assert_eq!(reply, WorkerReply::Ok(i + 1));
    }
    assert_eq!(
        spawns.load(Ordering::Relaxed),
        1,
        "healthy steady-state calls must spawn zero extra threads"
    );

    let failed = worker.call(99, Duration::from_secs(1), || {}, || false);
    assert!(matches!(failed, WorkerReply::Failed(_)));

    let recovered = worker.call(41, Duration::from_secs(1), || {}, || false);
    assert_eq!(recovered, WorkerReply::Ok(42));
    assert_eq!(
        spawns.load(Ordering::Relaxed),
        2,
        "exactly one replacement thread should spawn after a panic"
    );
}

/// Shared watcher starts lazily on first subscriber, stops promptly when the
/// last subscriber drops, and restarts cleanly for a later subscriber.
#[test]
fn config_watch_stops_cleanly_when_no_services_are_subscribed() {
    let timing = WatchTiming {
        look_every: Duration::from_secs(30),
        look_whole_every: Duration::from_secs(60),
        disk_limit: Duration::from_secs(5),
    };
    let watch = ConfigWatch::with_reader(timing, |_known| {
        Ok(Some((None, Arc::new(RuviConfig::default()))))
    });
    assert!(!watch.is_running());

    let (tx1, _rx1) = mpsc::channel();
    let sub1 = watch.subscribe(&tx1).unwrap();
    let (tx2, _rx2) = mpsc::channel();
    let sub2 = watch.subscribe(&tx2).unwrap();
    assert!(watch.is_running());
    assert_eq!(watch.watcher_spawns(), 1);

    drop(sub1);
    assert!(watch.is_running());

    drop(sub2);
    assert!(
        wait_until(Duration::from_secs(1), || !watch.is_running()),
        "watcher must exit promptly once the last subscriber drops"
    );

    let (tx3, _rx3) = mpsc::channel();
    let sub3 = watch.subscribe(&tx3).unwrap();
    assert!(watch.is_running());
    assert_eq!(watch.watcher_spawns(), 2);
    drop(sub3);
    assert!(wait_until(Duration::from_secs(1), || !watch.is_running()));
}

/// Multiple subscribers share one config watcher and one disk worker thread,
/// performing O(1) reads across all subscribers with zero steady-state spawns.
#[test]
fn shared_watcher_performs_single_read_across_subscribers_with_zero_extra_spawns() {
    let reads = Arc::new(AtomicUsize::new(0));
    let reads_clone = Arc::clone(&reads);
    let stamp_val: Stamp = Some((1, 2, 3, [4, 5, 6, 7]));
    let watch = ConfigWatch::with_reader(fast_timing(), move |known| {
        if known == Some(stamp_val) {
            return Ok(None);
        }
        reads_clone.fetch_add(1, Ordering::Relaxed);
        Ok(Some((stamp_val, Arc::new(RuviConfig::default()))))
    });

    let mut subs = Vec::new();
    let mut rxs = Vec::new();
    for _ in 0..4 {
        let (tx, rx) = mpsc::channel();
        subs.push(watch.subscribe(&tx).unwrap());
        rxs.push(rx);
    }

    // Wait for initial broadcast + one full refresh window (~120ms).
    assert!(wait_until(Duration::from_secs(2), || {
        subs[0]
            .latest()
            .is_some_and(|snap| snap.generation >= 2 && snap.outcome.is_ok())
    }));

    assert_eq!(watch.watcher_spawns(), 1);
    assert_eq!(watch.disk_worker_spawns(), 1);
    let total_reads = reads.load(Ordering::Relaxed);
    assert!(
        (2..=3).contains(&total_reads),
        "expected O(1) reads across 4 subscribers, got {total_reads}"
    );
    drop(subs);
    drop(rxs);
}

/// A hung `config.toml` read broadcasts a fail-closed error after `disk_limit`,
/// discards the late answer, and recovers on a replacement worker thread.
#[test]
fn hanging_config_read_broadcasts_error_discards_late_answer_and_recovers() {
    let timing = WatchTiming {
        look_every: Duration::from_millis(15),
        look_whole_every: Duration::from_secs(30),
        disk_limit: Duration::from_millis(30),
    };
    let should_hang = Arc::new(AtomicBool::new(true));
    let (late_tx, late_rx) = mpsc::channel::<()>();
    let late_rx = Arc::new(Mutex::new(late_rx));
    let should_hang_clone = Arc::clone(&should_hang);

    let watch = ConfigWatch::with_reader(timing, move |_known| {
        if should_hang_clone.swap(false, Ordering::SeqCst) {
            let _ = late_rx.lock().unwrap().recv();
            return Ok(Some((None, Arc::new(RuviConfig::default()))));
        }
        Ok(Some((None, Arc::new(RuviConfig::default()))))
    });

    let (tx, _rx) = mpsc::channel();
    let sub = watch.subscribe(&tx).unwrap();

    // Must fail closed after disk_limit.
    assert!(wait_until(Duration::from_secs(1), || {
        sub.latest().is_some_and(|snap| snap.outcome.is_err())
    }));
    let err_gen = sub.latest().unwrap().generation;

    // Release the hung disk; its late answer must be ignored (not applied as
    // a new Ok generation from the hung call itself), then the next tick
    // recovers using a fresh replacement disk worker.
    late_tx.send(()).unwrap();
    assert!(wait_until(Duration::from_secs(1), || {
        sub.latest()
            .is_some_and(|snap| snap.generation > err_gen && snap.outcome.is_ok())
    }));
    assert_eq!(
        watch.disk_worker_spawns(),
        2,
        "expected exactly one replacement disk worker after timeout"
    );
    drop(sub);
}
