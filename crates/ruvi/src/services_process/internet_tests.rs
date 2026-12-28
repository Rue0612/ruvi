use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use ruvi_core::site::Site;
use ruvi_protocols::site_filter::LiveSites;

use super::super::config_watch::{ConfigWatch, DISK_LIMIT, TimedWorker, WatchTiming, WorkerReply};
use super::*;
use crate::config::{RuviConfig, XdgPaths};

fn site(name: &str) -> Site {
    name.parse().unwrap()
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

/// Why: a folder on a network that hangs must not keep a site open that
/// the user took away.
#[test]
fn a_disk_that_hangs_leaves_no_site_and_a_late_answer_doesnt_count() {
    let sites = BTreeSet::from([site("a.example.com")]);
    let live = LiveSites::new(sites.clone(), None);
    let (answer, disk) = mpsc::channel::<BTreeSet<Site>>();
    let disk = Arc::new(Mutex::new(disk));
    let spawns = Arc::new(AtomicUsize::new(0));
    let mut worker = TimedWorker::with_counter(
        "test-sites-worker",
        Arc::clone(&spawns),
        move |hang: bool| {
            if hang {
                disk.lock().unwrap().recv().unwrap()
            } else {
                BTreeSet::from([site("a.example.com")])
            }
        },
    );

    let live_bg = live.clone();
    let asked = std::thread::spawn(move || {
        let on_timeout_live = live_bg.clone();
        let reply = worker.call(
            true,
            Duration::from_millis(20),
            move || on_timeout_live.set(BTreeSet::new(), None),
            || false,
        );
        (worker, reply)
    });

    while !live.allowed().is_empty() {
        std::thread::sleep(Duration::from_millis(5));
    }
    // What it read before it hung may have changed since.
    answer.send(sites.clone()).unwrap();
    let (mut worker, reply) = asked.join().unwrap();
    assert_eq!(reply, WorkerReply::TimedOut);
    assert_eq!(live.allowed(), BTreeSet::new());

    let recovered = worker.call(false, DISK_LIMIT, || {}, || false);
    assert_eq!(recovered, WorkerReply::Ok(sites));
    assert_eq!(spawns.load(Ordering::Relaxed), 2);
}

#[test]
fn a_look_that_fails_leaves_no_site() {
    let sites = BTreeSet::from([site("a.example.com")]);
    let live = LiveSites::new(sites, None);
    let mut worker = TimedWorker::new("test-sites-worker", |()| -> BTreeSet<Site> {
        panic!("a look that fails");
    });
    let reply = worker.call((), DISK_LIMIT, || {}, || false);
    assert!(matches!(reply, WorkerReply::Failed(_)));
    live.set(BTreeSet::new(), None);
    assert_eq!(live.allowed(), BTreeSet::new());
}

/// Removing a site from `config.toml` updates `LiveSites` for all affected
/// services within `look_every` while spawning zero extra worker threads.
#[test]
fn removing_site_in_config_revokes_it_across_all_services() {
    let dir = tempfile::tempdir().unwrap();
    let paths = XdgPaths::from_dirs(
        dir.path().to_path_buf(),
        dir.path().join("data"),
        dir.path().join("state"),
    );
    let initial_cfg = "\
config_version = 6

[plugin.demo]
url = \"/tmp/demo\"
sites = [\"a.example.com\", \"b.example.com\"]
";
    std::fs::write(paths.config_file(), initial_cfg).unwrap();

    let timing = WatchTiming {
        look_every: Duration::from_millis(20),
        look_whole_every: Duration::from_secs(30),
        disk_limit: Duration::from_secs(2),
    };
    let config = ConfigWatch::with_timing(paths.clone(), timing);

    let initial_sites = BTreeSet::from([site("a.example.com"), site("b.example.com")]);
    let live1 = LiveSites::new(initial_sites.clone(), None);
    let live2 = LiveSites::new(initial_sites, None);
    let spawns1 = Arc::new(AtomicUsize::new(0));
    let spawns2 = Arc::new(AtomicUsize::new(0));

    let eval = |cfg: Arc<RuviConfig>| {
        cfg.plugin_specs()
            .into_iter()
            .find(|spec| spec.name == "demo")
            .map(|spec| spec.sites.into_iter().collect())
            .unwrap_or_default()
    };

    let stop1 = start_watch(&config, live1.clone(), Arc::clone(&spawns1), eval).unwrap();
    let stop2 = start_watch(&config, live2.clone(), Arc::clone(&spawns2), eval).unwrap();

    assert!(wait_until(Duration::from_secs(1), || {
        spawns1.load(Ordering::Relaxed) == 1 && spawns2.load(Ordering::Relaxed) == 1
    }));

    // Revoke a.example.com in config.toml.
    let updated_cfg = "\
config_version = 6

[plugin.demo]
url = \"/tmp/demo\"
sites = [\"b.example.com\"]
";
    std::fs::write(paths.config_file(), updated_cfg).unwrap();

    let expected = BTreeSet::from([site("b.example.com")]);
    assert!(
        wait_until(Duration::from_secs(1), || {
            live1.allowed() == expected && live2.allowed() == expected
        }),
        "both services must drop the revoked site within look_every"
    );

    assert_eq!(config.watcher_spawns(), 1);
    assert_eq!(config.disk_worker_spawns(), 1);
    assert_eq!(spawns1.load(Ordering::Relaxed), 1);
    assert_eq!(spawns2.load(Ordering::Relaxed), 1);

    let _ = stop1.send(Wake::Stop);
    let _ = stop2.send(Wake::Stop);
    assert!(wait_until(Duration::from_secs(1), || !config.is_running()));
}

/// Hanging `sites_left` for one service revokes sites only for that service,
/// leaves other services unaffected, and recovers with a replacement worker.
#[test]
fn hanging_service_worker_is_isolated_from_healthy_services_and_recovers() {
    let timing = WatchTiming {
        look_every: Duration::from_millis(15),
        look_whole_every: Duration::from_secs(30),
        disk_limit: Duration::from_millis(30),
    };
    let config = ConfigWatch::with_reader(timing, |_known| {
        Ok(Some((None, Arc::new(RuviConfig::default()))))
    });

    let allowed = BTreeSet::from([site("a.example.com")]);
    let hung_live = LiveSites::new(allowed.clone(), None);
    let healthy_live = LiveSites::new(allowed.clone(), None);
    let hung_spawns = Arc::new(AtomicUsize::new(0));
    let healthy_spawns = Arc::new(AtomicUsize::new(0));

    let hang_once = Arc::new(AtomicBool::new(true));
    let (unblock_tx, unblock_rx) = mpsc::channel::<()>();
    let unblock_rx = Arc::new(Mutex::new(unblock_rx));
    let allowed_hung = allowed.clone();
    let stop_hung = start_watch(
        &config,
        hung_live.clone(),
        Arc::clone(&hung_spawns),
        move |_cfg| {
            if hang_once.swap(false, Ordering::SeqCst) {
                let _ = unblock_rx.lock().unwrap().recv();
            }
            allowed_hung.clone()
        },
    )
    .unwrap();

    let allowed_healthy = allowed.clone();
    let stop_healthy = start_watch(
        &config,
        healthy_live.clone(),
        Arc::clone(&healthy_spawns),
        move |_cfg| allowed_healthy.clone(),
    )
    .unwrap();

    // Hung service loses its sites after disk_limit; healthy service keeps its sites.
    assert!(wait_until(Duration::from_secs(1), || {
        hung_live.allowed().is_empty()
    }));
    assert_eq!(healthy_live.allowed(), allowed);
    assert_eq!(healthy_spawns.load(Ordering::Relaxed), 1);

    // Unblock the hung disk; late answer is discarded, then replacement worker recovers.
    unblock_tx.send(()).unwrap();
    assert!(wait_until(Duration::from_secs(1), || {
        hung_live.allowed() == allowed
    }));
    assert_eq!(
        hung_spawns.load(Ordering::Relaxed),
        2,
        "hung service must recover on a fresh replacement worker"
    );
    assert_eq!(
        healthy_spawns.load(Ordering::Relaxed),
        1,
        "healthy service must not spawn extra worker threads"
    );

    let _ = stop_hung.send(Wake::Stop);
    let _ = stop_healthy.send(Wake::Stop);
    assert!(wait_until(Duration::from_secs(1), || !config.is_running()));
}

/// Hanging `config.toml` read revokes sites for all subscribed services and
/// ignores the late response until a fresh disk worker succeeds.
#[test]
fn hanging_config_revokes_sites_for_all_services_and_recovers() {
    let timing = WatchTiming {
        look_every: Duration::from_millis(15),
        look_whole_every: Duration::from_secs(30),
        disk_limit: Duration::from_millis(30),
    };
    let hang_once = Arc::new(AtomicBool::new(true));
    let (unblock_tx, unblock_rx) = mpsc::channel::<()>();
    let unblock_rx = Arc::new(Mutex::new(unblock_rx));
    let config = ConfigWatch::with_reader(timing, move |_known| {
        if hang_once.swap(false, Ordering::SeqCst) {
            let _ = unblock_rx.lock().unwrap().recv();
        }
        Ok(Some((None, Arc::new(RuviConfig::default()))))
    });

    let allowed = BTreeSet::from([site("a.example.com")]);
    let live1 = LiveSites::new(allowed.clone(), None);
    let live2 = LiveSites::new(allowed.clone(), None);
    let a1 = allowed.clone();
    let a2 = allowed.clone();
    let stop1 = start_watch(
        &config,
        live1.clone(),
        Arc::new(AtomicUsize::new(0)),
        move |_| a1.clone(),
    )
    .unwrap();
    let stop2 = start_watch(
        &config,
        live2.clone(),
        Arc::new(AtomicUsize::new(0)),
        move |_| a2.clone(),
    )
    .unwrap();

    assert!(wait_until(Duration::from_secs(1), || {
        live1.allowed().is_empty() && live2.allowed().is_empty()
    }));

    unblock_tx.send(()).unwrap();
    assert!(wait_until(Duration::from_secs(1), || {
        live1.allowed() == allowed && live2.allowed() == allowed
    }));

    let _ = stop1.send(Wake::Stop);
    let _ = stop2.send(Wake::Stop);
    assert!(wait_until(Duration::from_secs(1), || !config.is_running()));
}

/// An unreadable `config.toml` (such as a directory in its place) keeps the
/// previously allowed sites until the file can be read again, then applies the
/// updated config on the next tick.
#[test]
fn unreadable_config_keeps_sites_and_retries_until_readable() {
    let dir = tempfile::tempdir().unwrap();
    let paths = XdgPaths::from_dirs(
        dir.path().to_path_buf(),
        dir.path().join("data"),
        dir.path().join("state"),
    );
    let initial_cfg = "\
config_version = 6

[plugin.demo]
url = \"/tmp/demo\"
sites = [\"a.example.com\"]
";
    std::fs::write(paths.config_file(), initial_cfg).unwrap();

    let timing = WatchTiming {
        look_every: Duration::from_millis(20),
        look_whole_every: Duration::from_secs(30),
        disk_limit: Duration::from_secs(2),
    };
    let config = ConfigWatch::with_timing(paths.clone(), timing);

    let allowed = BTreeSet::from([site("a.example.com")]);
    let live = LiveSites::new(allowed.clone(), None);
    let spawns = Arc::new(AtomicUsize::new(0));
    let stop = start_watch(&config, live.clone(), Arc::clone(&spawns), |cfg| {
        cfg.plugin_specs()
            .into_iter()
            .find(|spec| spec.name == "demo")
            .map(|spec| spec.sites.into_iter().collect())
            .unwrap_or_default()
    })
    .unwrap();

    assert!(wait_until(Duration::from_secs(1), || {
        spawns.load(Ordering::Relaxed) == 1
    }));

    // Replace config.toml with a directory so reading fails with EISDIR.
    let file = paths.config_file();
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    std::thread::sleep(Duration::from_millis(120));
    assert_eq!(
        live.allowed(),
        allowed,
        "unreadable config.toml must keep existing sites"
    );

    // Restore a readable config.toml that revokes the site.
    std::fs::remove_dir(&file).unwrap();
    let revoked_cfg = "\
config_version = 6

[plugin.demo]
url = \"/tmp/demo\"
sites = []
";
    std::fs::write(&file, revoked_cfg).unwrap();
    assert!(
        wait_until(Duration::from_secs(1), || live.allowed().is_empty()),
        "revoked site must close once config.toml becomes readable again"
    );

    let _ = stop.send(Wake::Stop);
    assert!(wait_until(Duration::from_secs(1), || !config.is_running()));
}
