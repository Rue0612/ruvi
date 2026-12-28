//! One process-wide watcher for `config.toml` shared by every running service
//! in `ruvi-services`, plus the reusable timed worker primitive used to keep
//! disk hangs and panics isolated without spawning a thread per tick.

use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::os::unix::fs::MetadataExt as _;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::server::note;
use crate::config::{RuviConfig, XdgPaths};

/// How often `config.toml` is looked at while a service has sites. No event of
/// the system tells every change, such as one behind a link or on a network.
pub(super) const LOOK_EVERY: Duration = Duration::from_secs(1);
/// How often all is read again even so: a link on the way to a folder in
/// `projects` can lead elsewhere, or a disk may have hidden it for a moment.
pub(super) const LOOK_WHOLE_EVERY: Duration = Duration::from_secs(10);
/// How long the disk may take to tell which sites are left. After that none
/// is, until it does.
pub(super) const DISK_LIMIT: Duration = Duration::from_secs(10);
/// How often a timed-out wait checks whether its owner has stopped.
const HANG_POLL: Duration = Duration::from_millis(50);

/// Timing parameters for [`ConfigWatch`] and per-service site watchers.
#[derive(Clone, Copy, Debug)]
pub(super) struct WatchTiming {
    pub look_every: Duration,
    pub look_whole_every: Duration,
    pub disk_limit: Duration,
}

impl Default for WatchTiming {
    fn default() -> Self {
        Self {
            look_every: LOOK_EVERY,
            look_whole_every: LOOK_WHOLE_EVERY,
            disk_limit: DISK_LIMIT,
        }
    }
}

/// Which file `config.toml` is, and when it changed. `None` without one.
pub(super) type Stamp = Option<(u64, u64, u64, [i64; 4])>;

/// One check of `config.toml`: `Ok(None)` when the stamp is unchanged,
/// `Ok(Some((stamp, config)))` when re-read, or `Err(reason)` on failure.
pub(super) type ConfigLook = Result<Option<(Stamp, Arc<RuviConfig>)>, String>;

type ConfigReader = Arc<dyn Fn(Option<Stamp>) -> ConfigLook + Send + Sync>;

/// Message sent to a service's watcher thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Wake {
    /// A new config generation (valid or fail-closed error) is available.
    Config,
    /// The service is stopping.
    Stop,
}

/// Latest config broadcast from [`ConfigWatch`].
#[derive(Clone, Debug)]
pub(super) struct ConfigSnapshot {
    pub generation: u64,
    pub outcome: Result<Arc<RuviConfig>, String>,
}

/// Outcome of asking a [`TimedWorker`] to run one request within a time limit.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum WorkerReply<Res> {
    /// Answered within the time limit.
    Ok(Res),
    /// Worker thread panicked or could not be spawned.
    Failed(String),
    /// Exceeded the time limit; `on_timeout` has already run and any late
    /// response was discarded.
    TimedOut,
}

struct WorkerConn<Req, Res> {
    ask: Sender<Req>,
    told: Receiver<Res>,
}

/// Persistent worker thread that handles one request at a time with a timeout.
///
/// While calls succeed within the limit, zero new OS threads are spawned. If a
/// call panics or times out, the old worker is discarded and a fresh thread is
/// spawned on the next call.
pub(super) struct TimedWorker<Req, Res> {
    name: &'static str,
    handler: Arc<dyn Fn(Req) -> Res + Send + Sync>,
    live: Option<WorkerConn<Req, Res>>,
    spawns: Arc<AtomicUsize>,
}

impl<Req: Send + 'static, Res: Send + 'static> TimedWorker<Req, Res> {
    #[cfg(test)]
    pub(super) fn new(
        name: &'static str,
        handler: impl Fn(Req) -> Res + Send + Sync + 'static,
    ) -> Self {
        Self::with_counter(name, Arc::new(AtomicUsize::new(0)), handler)
    }

    pub(super) fn with_counter(
        name: &'static str,
        spawns: Arc<AtomicUsize>,
        handler: impl Fn(Req) -> Res + Send + Sync + 'static,
    ) -> Self {
        Self {
            name,
            handler: Arc::new(handler),
            live: None,
            spawns,
        }
    }

    /// Runs `req` on the persistent worker thread, enforcing `limit`.
    ///
    /// On timeout, `on_timeout` is invoked immediately before waiting for the
    /// hung worker to unblock (or for `should_stop` to return `true`), and any
    /// late result is discarded.
    pub(super) fn call(
        &mut self,
        req: Req,
        limit: Duration,
        on_timeout: impl FnOnce(),
        should_stop: impl FnMut() -> bool,
    ) -> WorkerReply<Res> {
        if let Err(err) = self.send_request(req) {
            return WorkerReply::Failed(err);
        }
        let Some(conn) = self.live.as_ref() else {
            return WorkerReply::Failed("Ruvi failed to read them".to_owned());
        };
        match conn.told.recv_timeout(limit) {
            Ok(res) => WorkerReply::Ok(res),
            Err(RecvTimeoutError::Disconnected) => {
                self.live = None;
                WorkerReply::Failed("Ruvi failed to read them".to_owned())
            }
            Err(RecvTimeoutError::Timeout) => {
                on_timeout();
                let old = self.live.take();
                if let Some(WorkerConn { ask, told }) = old {
                    // Drop `ask` first so the stuck worker exits once it
                    // finishes its hung syscall instead of waiting forever.
                    drop(ask);
                    wait_for_late_or_stop(&told, limit, should_stop);
                }
                WorkerReply::TimedOut
            }
        }
    }

    fn send_request(&mut self, req: Req) -> Result<(), String> {
        if self.live.is_none() {
            self.spawn()?;
        }
        let conn = self.live.as_ref().ok_or("Ruvi failed to read them")?;
        match conn.ask.send(req) {
            Ok(()) => Ok(()),
            Err(mpsc::SendError(req)) => {
                self.live = None;
                self.spawn()?;
                let conn = self.live.as_ref().ok_or("Ruvi failed to read them")?;
                conn.ask
                    .send(req)
                    .map_err(|_| "Ruvi failed to read them".to_owned())
            }
        }
    }

    fn spawn(&mut self) -> Result<(), String> {
        let (ask, req_rx) = mpsc::channel::<Req>();
        let (res_tx, told) = mpsc::channel::<Res>();
        let handler = Arc::clone(&self.handler);
        std::thread::Builder::new()
            .name(self.name.to_owned())
            .spawn(move || {
                while let Ok(req) = req_rx.recv() {
                    if res_tx.send(handler(req)).is_err() {
                        break;
                    }
                }
            })
            .map_err(|err| err.to_string())?;
        self.spawns.fetch_add(1, Ordering::Relaxed);
        self.live = Some(WorkerConn { ask, told });
        Ok(())
    }
}

fn wait_for_late_or_stop<Res>(
    told: &Receiver<Res>,
    limit: Duration,
    mut should_stop: impl FnMut() -> bool,
) {
    let poll = limit.min(HANG_POLL).max(Duration::from_millis(1));
    loop {
        if should_stop() {
            return;
        }
        match told.recv_timeout(poll) {
            Ok(_) | Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Shared process-wide `config.toml` watcher owned by `Answers`.
#[derive(Clone)]
pub(super) struct ConfigWatch {
    shared: Arc<Shared>,
}

impl fmt::Debug for ConfigWatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConfigWatch")
            .field("timing", &self.shared.timing)
            .finish_non_exhaustive()
    }
}

struct Shared {
    reader: ConfigReader,
    timing: WatchTiming,
    state: Mutex<State>,
    wake: Condvar,
    watcher_spawns: AtomicUsize,
    disk_worker_spawns: Arc<AtomicUsize>,
}

struct State {
    next_id: u64,
    subscribers: BTreeMap<u64, Sender<Wake>>,
    running: bool,
    generation: u64,
    latest: Option<ConfigSnapshot>,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn has_no_subscribers(&self) -> bool {
        self.lock().subscribers.is_empty()
    }

    fn publish(&self, outcome: Result<Arc<RuviConfig>, String>) {
        let mut state = self.lock();
        state.generation += 1;
        let snapshot = ConfigSnapshot {
            generation: state.generation,
            outcome,
        };
        state.latest = Some(snapshot);
        state
            .subscribers
            .retain(|_, tx| tx.send(Wake::Config).is_ok());
    }
}

impl ConfigWatch {
    /// Creates a shared config watcher for `paths` with production timings.
    pub(super) fn new(paths: XdgPaths) -> Self {
        Self::with_timing(paths, WatchTiming::default())
    }

    /// Creates a shared config watcher for `paths` with custom timings.
    pub(super) fn with_timing(paths: XdgPaths, timing: WatchTiming) -> Self {
        Self::with_reader(timing, move |known| look_config(&paths, known))
    }

    /// Creates a shared config watcher backed by a custom reader closure.
    pub(super) fn with_reader(
        timing: WatchTiming,
        reader: impl Fn(Option<Stamp>) -> ConfigLook + Send + Sync + 'static,
    ) -> Self {
        Self {
            shared: Arc::new(Shared {
                reader: Arc::new(reader),
                timing,
                state: Mutex::new(State {
                    next_id: 0,
                    subscribers: BTreeMap::new(),
                    running: false,
                    generation: 0,
                    latest: None,
                }),
                wake: Condvar::new(),
                watcher_spawns: AtomicUsize::new(0),
                disk_worker_spawns: Arc::new(AtomicUsize::new(0)),
            }),
        }
    }

    pub(super) fn timing(&self) -> WatchTiming {
        self.shared.timing
    }

    /// Subscribes a service to config broadcasts, starting the shared watcher
    /// thread if it is not already running.
    pub(super) fn subscribe(&self, wake_tx: &Sender<Wake>) -> io::Result<ConfigSub> {
        let mut state = self.shared.lock();
        state.next_id += 1;
        let id = state.next_id;
        let has_latest = state.latest.is_some();
        state.subscribers.insert(id, wake_tx.clone());
        if !state.running {
            let shared = Arc::clone(&self.shared);
            let started = std::thread::Builder::new()
                .name("service-config".to_owned())
                .spawn(move || run_watcher(&shared));
            if let Err(err) = started {
                state.subscribers.remove(&id);
                return Err(err);
            }
            self.shared.watcher_spawns.fetch_add(1, Ordering::Relaxed);
            state.running = true;
        } else if has_latest {
            let _ = wake_tx.send(Wake::Config);
        }
        Ok(ConfigSub {
            shared: Arc::clone(&self.shared),
            id,
        })
    }

    #[cfg(test)]
    pub(super) fn is_running(&self) -> bool {
        self.shared.lock().running
    }

    #[cfg(test)]
    pub(super) fn disk_worker_spawns(&self) -> usize {
        self.shared.disk_worker_spawns.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    pub(super) fn watcher_spawns(&self) -> usize {
        self.shared.watcher_spawns.load(Ordering::Relaxed)
    }
}

/// Active subscription to [`ConfigWatch`]. Dropping the last subscription
/// stops the shared watcher cleanly.
pub(super) struct ConfigSub {
    shared: Arc<Shared>,
    id: u64,
}

impl ConfigSub {
    pub(super) fn latest(&self) -> Option<ConfigSnapshot> {
        self.shared.lock().latest.clone()
    }
}

impl Drop for ConfigSub {
    fn drop(&mut self) {
        let mut state = self.shared.lock();
        state.subscribers.remove(&self.id);
        if state.subscribers.is_empty() {
            self.shared.wake.notify_all();
        }
    }
}

fn run_watcher(shared: &Arc<Shared>) {
    let reader = Arc::clone(&shared.reader);
    let mut worker = TimedWorker::with_counter(
        "service-config-disk",
        Arc::clone(&shared.disk_worker_spawns),
        move |known| reader(known),
    );
    let mut applied = None;
    let mut again = Instant::now();
    let mut said = String::new();
    let timing = shared.timing;

    loop {
        if stop_if_unused(shared) {
            return;
        }
        let known = applied.filter(|_| Instant::now() < again);
        let timeout_shared = Arc::clone(shared);
        let reply = worker.call(
            known,
            timing.disk_limit,
            move || {
                let msg =
                    "the disk doesn't tell which sites are left, so there are none until it does";
                note(msg);
                timeout_shared.publish(Err(msg.to_owned()));
            },
            || shared.has_no_subscribers(),
        );
        match reply {
            WorkerReply::Ok(Ok(None)) => {}
            WorkerReply::Ok(Ok(Some((stamp, config)))) => {
                applied = Some(stamp);
                again = Instant::now() + timing.look_whole_every;
                said.clear();
                shared.publish(Ok(config));
            }
            // It is read again even if it doesn't change: the disk can be at
            // fault. Keep existing sites while `config.toml` is unreadable or
            // invalid, matching `KEPT_PREVIOUS` semantics.
            WorkerReply::Ok(Err(why)) => {
                applied = None;
                if why != said {
                    note(&format!("cannot tell which sites are left: {why}"));
                    said.clone_from(&why);
                }
            }
            WorkerReply::Failed(why) => {
                applied = None;
                if why != said {
                    note(&format!("cannot tell which sites are left: {why}"));
                    said.clone_from(&why);
                }
                shared.publish(Err(why));
            }
            WorkerReply::TimedOut => {
                applied = None;
                "the disk answers again".clone_into(&mut said);
            }
        }
        if wait_or_stop(shared, timing.look_every) {
            return;
        }
    }
}

fn stop_if_unused(shared: &Shared) -> bool {
    let mut state = shared.lock();
    if state.subscribers.is_empty() {
        state.running = false;
        state.latest = None;
        true
    } else {
        false
    }
}

fn wait_or_stop(shared: &Shared, delay: Duration) -> bool {
    let state = shared.lock();
    let (mut state, _) = shared
        .wake
        .wait_timeout_while(state, delay, |s| !s.subscribers.is_empty())
        .unwrap_or_else(PoisonError::into_inner);
    if state.subscribers.is_empty() {
        state.running = false;
        state.latest = None;
        true
    } else {
        false
    }
}

/// Reads `config.toml` unless its metadata stamp still matches `known`.
pub(super) fn look_config(paths: &XdgPaths, known: Option<Stamp>) -> ConfigLook {
    // Taken first, so that a change while it is read counts again.
    let current = stamp(&paths.config_file());
    if known == Some(current) {
        return Ok(None);
    }
    let config = RuviConfig::look(paths)?;
    Ok(Some((current, Arc::new(config))))
}

pub(super) fn stamp(file: &Path) -> Stamp {
    let meta = std::fs::metadata(file).ok()?;
    let times = [
        meta.mtime(),
        meta.mtime_nsec(),
        meta.ctime(),
        meta.ctime_nsec(),
    ];
    Some((meta.dev(), meta.ino(), meta.size(), times))
}

#[cfg(test)]
#[path = "config_watch_tests.rs"]
mod tests;
