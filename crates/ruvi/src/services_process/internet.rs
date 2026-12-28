//! What a service reaches outside this computer: the sites that `config.toml`
//! lists, through a filter of Ruvi's, and nothing else (decision 0057).
//!
//! While a service runs it never gets a site that it didn't start with. A
//! process-wide [`ConfigWatch`] reads `config.toml` when it changes, also when
//! no window is open, and each service's [`Watch`] re-evaluates its project
//! sites on a persistent worker thread and closes what the user took away.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::Instant;

use ruvi_core::site::Site;
use ruvi_protocols::site_filter::{LiveSites, SiteFilter};

use super::config_watch::{ConfigSub, ConfigWatch, TimedWorker, Wake, WatchTiming, WorkerReply};
use super::server::note;
use crate::config::RuviConfig;
use crate::service::Found;

/// File name of the filter's socket, beside the one of the service.
const SOCKET_NAME: &str = "sites.sock";

/// The way of one service to its sites. Dropping it closes the way, also for
/// whoever got a connection to it from the service.
#[derive(Debug)]
pub(super) struct Internet {
    _filter: SiteFilter,
    /// Ends the thread of the [`Watch`] when dropped.
    stop: Sender<Wake>,
    live: LiveSites,
    socket: PathBuf,
}

impl Internet {
    /// Opens the way to the sites of `found`, whose sandbox alone sees
    /// `folder`. `None` when it has no site: then it has no network.
    pub(super) fn open(
        found: &Found,
        folder: &Path,
        config: &ConfigWatch,
    ) -> io::Result<Option<Self>> {
        let sites = found.access.sites.clone();
        if sites.is_empty() {
            return Ok(None);
        }
        let live = LiveSites::new(sites, None);
        let found = Arc::new(found.clone());
        let stop = start_watch(
            config,
            live.clone(),
            Arc::new(AtomicUsize::new(0)),
            move |cfg: Arc<RuviConfig>| found.sites_left(&cfg),
        )?;
        let socket = folder.join(SOCKET_NAME);
        Ok(Some(Self {
            _filter: SiteFilter::start(&socket, live.clone())?,
            stop,
            live,
            socket,
        }))
    }

    /// Where the filter listens.
    pub(super) fn socket(&self) -> &Path {
        &self.socket
    }

    /// The sites it has right now.
    pub(super) fn sites(&self) -> LiveSites {
        self.live.clone()
    }
}

impl Drop for Internet {
    fn drop(&mut self) {
        self.live.close();
        let _ = self.stop.send(Wake::Stop);
    }
}

/// Starts a per-service [`Watch`] subscribed to `config` with a persistent
/// worker thread evaluating `sites_left`.
pub(super) fn start_watch(
    config: &ConfigWatch,
    live: LiveSites,
    worker_spawns: Arc<AtomicUsize>,
    sites_left: impl Fn(Arc<RuviConfig>) -> BTreeSet<Site> + Send + Sync + 'static,
) -> io::Result<Sender<Wake>> {
    let (wake_tx, wake_rx) = mpsc::channel();
    let sub = config.subscribe(&wake_tx)?;
    let watch = Watch {
        sub,
        live,
        rx: wake_rx,
        timing: config.timing(),
        worker: TimedWorker::with_counter("service-sites-worker", worker_spawns, sites_left),
    };
    // One for each service: the project disk of one can hang without
    // stalling the shared config watcher or other services.
    std::thread::Builder::new()
        .name("service-sites".to_owned())
        .spawn(move || watch.run())?;
    Ok(wake_tx)
}

/// Keeps the sites of one service to what `config.toml` lists.
struct Watch {
    sub: ConfigSub,
    live: LiveSites,
    /// Wakes on new config generations or when the service closes.
    rx: Receiver<Wake>,
    timing: WatchTiming,
    worker: TimedWorker<Arc<RuviConfig>, BTreeSet<Site>>,
}

impl Watch {
    fn run(mut self) {
        let mut applied_gen = None;
        let mut again = Instant::now();
        let mut said = String::new();
        let mut stopped = false;

        loop {
            if drain_stop(&self.rx) {
                return;
            }
            if let Some(snapshot) = self.sub.latest() {
                let is_new = applied_gen != Some(snapshot.generation);
                let refresh_due = Instant::now() >= again;
                match snapshot.outcome {
                    Err(_) => {
                        if is_new {
                            self.live.set(BTreeSet::new(), None);
                            applied_gen = Some(snapshot.generation);
                            again = Instant::now() + self.timing.look_whole_every;
                        }
                    }
                    Ok(config) if is_new || refresh_due => {
                        let live = self.live.clone();
                        let reply = self.worker.call(
                            config,
                            self.timing.disk_limit,
                            move || {
                                live.set(BTreeSet::new(), None);
                                note(
                                    "the disk doesn't tell which sites are left, so there are none until it does",
                                );
                            },
                            || {
                                if drain_stop(&self.rx) {
                                    stopped = true;
                                }
                                stopped
                            },
                        );
                        match reply {
                            WorkerReply::Ok(left) => {
                                self.live.set(left, None);
                                applied_gen = Some(snapshot.generation);
                                again = Instant::now() + self.timing.look_whole_every;
                                said.clear();
                            }
                            WorkerReply::Failed(why) => {
                                self.live.set(BTreeSet::new(), None);
                                applied_gen = None;
                                again = Instant::now() + self.timing.look_every;
                                if why != said {
                                    note(&format!("cannot tell which sites are left: {why}"));
                                    said = why;
                                }
                            }
                            WorkerReply::TimedOut => {
                                applied_gen = None;
                                again = Instant::now() + self.timing.look_every;
                                "the disk answers again".clone_into(&mut said);
                                if stopped {
                                    return;
                                }
                            }
                        }
                    }
                    Ok(_) => {}
                }
            }
            let wait_for = again.saturating_duration_since(Instant::now());
            let wait_for = if applied_gen.is_none() && self.sub.latest().is_none() {
                self.timing.look_whole_every
            } else {
                wait_for
            };
            match self.rx.recv_timeout(wait_for) {
                Ok(Wake::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(Wake::Config) | Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

/// Drains queued wake messages, returning `true` if the watcher must stop.
fn drain_stop(rx: &Receiver<Wake>) -> bool {
    loop {
        match rx.try_recv() {
            Ok(Wake::Config) => {}
            Ok(Wake::Stop) | Err(TryRecvError::Disconnected) => return true,
            Err(TryRecvError::Empty) => return false,
        }
    }
}

#[cfg(test)]
#[path = "internet_tests.rs"]
mod tests;
