//! What a service reaches outside this computer: the sites that `config.toml`
//! lists, through a filter of Ruvi's, and nothing else (decision 0057).
//!
//! The list only gets shorter while a service runs. [`SiteWatch`] reads
//! `config.toml` again when it changes, also when no window is open, and
//! closes what the user took away. A new site counts from the next start.

use std::collections::BTreeMap;
use std::io;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ruvi_protocols::site_filter::{LiveSites, SiteFilter};

use super::server::note;
use crate::config::{RuviConfig, XdgPaths};
use crate::service::{Found, with_disk};

/// File name of the filter's socket, beside the one of the service.
const SOCKET_NAME: &str = "sites.sock";
/// How often `config.toml` is looked at while a service has sites. No event of
/// the system tells every change, such as one behind a link or on a network.
const LOOK_EVERY: Duration = Duration::from_secs(1);

/// The way of one service to its sites. Dropping it closes the way.
#[derive(Debug)]
pub(super) struct Internet {
    _filter: SiteFilter,
    _watched: Watched,
    socket: PathBuf,
}

impl Internet {
    /// Opens the way to the sites of `found`, whose sandbox alone sees
    /// `folder`. `None` when it has no site: then it has no network.
    pub(super) fn open(
        found: &Found,
        folder: &Path,
        watch: &Arc<SiteWatch>,
    ) -> io::Result<Option<Self>> {
        let sites = found.access.sites.clone();
        if sites.is_empty() {
            return Ok(None);
        }
        let live = LiveSites::new(sites, None);
        let socket = folder.join(SOCKET_NAME);
        Ok(Some(Self {
            _filter: SiteFilter::start(&socket, live.clone())?,
            _watched: watch.add(found.clone(), live),
            socket,
        }))
    }

    /// Where the filter listens.
    pub(super) fn socket(&self) -> &Path {
        &self.socket
    }
}

#[derive(Debug, Default)]
struct Inner {
    services: BTreeMap<u64, (Arc<Found>, LiveSites)>,
    next: u64,
    /// One was added, and `config.toml` may have changed since it was read.
    is_new: bool,
}

/// Which file `config.toml` is, and when it changed. `None` without one.
type Stamp = Option<(u64, u64, u64, [i64; 4])>;

/// Keeps the sites of every running service to what `config.toml` lists.
#[derive(Debug)]
pub(super) struct SiteWatch {
    paths: XdgPaths,
    inner: Mutex<Inner>,
    added: Condvar,
}

impl SiteWatch {
    /// Starts it, on a thread of its own: a config folder can be on a network
    /// that hangs.
    pub(super) fn start(paths: XdgPaths) -> io::Result<Arc<Self>> {
        let watch = Arc::new(Self {
            paths,
            inner: Mutex::default(),
            added: Condvar::new(),
        });
        let thread = std::thread::Builder::new().name("services-sites".to_owned());
        let own = Arc::clone(&watch);
        thread.spawn(move || own.run())?;
        Ok(watch)
    }

    fn add(self: &Arc<Self>, found: Found, live: LiveSites) -> Watched {
        let mut inner = self.lock();
        let id = inner.next;
        inner.next += 1;
        inner.is_new = true;
        inner.services.insert(id, (Arc::new(found), live));
        self.added.notify_one();
        Watched {
            watch: Arc::clone(self),
            id,
        }
    }

    fn run(&self) {
        let mut applied = None;
        loop {
            let is_new = self.wait();
            // Taken first, so that a change while it is read counts again.
            let stamp = stamp(&self.paths.config_file());
            if is_new || applied != Some(stamp) {
                applied = self.apply().then_some(stamp);
            }
        }
    }

    /// Waits until it is time to look again. Returns whether a service was
    /// added.
    fn wait(&self) -> bool {
        let inner = self.lock();
        let inner = self
            .added
            .wait_while(inner, |inner| inner.services.is_empty())
            .unwrap_or_else(PoisonError::into_inner);
        let waited = self
            .added
            .wait_timeout_while(inner, LOOK_EVERY, |inner| !inner.is_new);
        let mut inner = waited.unwrap_or_else(PoisonError::into_inner).0;
        std::mem::take(&mut inner.is_new)
    }

    /// Takes from every service the sites that aren't listed any more. Returns
    /// whether that worked for all.
    fn apply(&self) -> bool {
        let config = match RuviConfig::load_for_reload_warnings(&self.paths) {
            Ok((config, _)) => Arc::new(config),
            Err(err) => {
                // As in a window: what counted before goes on.
                note(&format!("the sites stay as they are: {err}"));
                return true;
            }
        };
        let services: Vec<_> = self.lock().services.values().cloned().collect();
        let mut is_done = true;
        for (found, live) in services {
            let config = Arc::clone(&config);
            match with_disk(move || Ok(found.sites_left(&config))) {
                Ok(left) => live.set(left, None),
                Err(err) => {
                    note(&format!("cannot tell which sites are left: {err}"));
                    is_done = false;
                }
            }
        }
        is_done
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // Nothing here can leave it half changed.
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A service whose sites are kept to `config.toml`, until this is dropped.
#[derive(Debug)]
struct Watched {
    watch: Arc<SiteWatch>,
    id: u64,
}

impl Drop for Watched {
    fn drop(&mut self) {
        self.watch.lock().services.remove(&self.id);
    }
}

fn stamp(file: &Path) -> Stamp {
    let meta = std::fs::metadata(file).ok()?;
    let times = [
        meta.mtime(),
        meta.mtime_nsec(),
        meta.ctime(),
        meta.ctime_nsec(),
    ];
    Some((meta.dev(), meta.ino(), meta.size(), times))
}
