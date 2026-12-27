//! What a service reaches outside this computer: the sites that `config.toml`
//! lists, through a filter of Ruvi's, and nothing else (decision 0057).
//!
//! While a service runs it never gets a site that it didn't start with. A
//! [`Watch`] reads `config.toml` again when it changes, also when no window is
//! open, and closes what the user took away.

use std::collections::BTreeSet;
use std::io;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use ruvi_core::site::Site;
use ruvi_protocols::site_filter::{LiveSites, SiteFilter};

use super::server::note;
use crate::config::{RuviConfig, XdgPaths};
use crate::service::Found;

/// File name of the filter's socket, beside the one of the service.
const SOCKET_NAME: &str = "sites.sock";
/// How often `config.toml` is looked at while a service has sites. No event of
/// the system tells every change, such as one behind a link or on a network.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// How long the disk may take to tell which sites are left. After that none
/// is, until it does.
const DISK_LIMIT: Duration = Duration::from_secs(10);

/// The way of one service to its sites. Dropping it closes the way, also for
/// whoever got a connection to it from the service.
#[derive(Debug)]
pub(super) struct Internet {
    _filter: SiteFilter,
    /// Ends the thread of the [`Watch`] when dropped.
    _runs: Sender<()>,
    live: LiveSites,
    socket: PathBuf,
}

impl Internet {
    /// Opens the way to the sites of `found`, whose sandbox alone sees
    /// `folder`. `None` when it has no site: then it has no network.
    pub(super) fn open(found: &Found, folder: &Path, paths: &XdgPaths) -> io::Result<Option<Self>> {
        let sites = found.access.sites.clone();
        if sites.is_empty() {
            return Ok(None);
        }
        let live = LiveSites::new(sites, None);
        let (runs, ends) = mpsc::channel();
        let watch = Watch {
            paths: paths.clone(),
            found: Arc::new(found.clone()),
            live: live.clone(),
            ends,
        };
        // One for each service: the disk of one can hang.
        std::thread::Builder::new()
            .name("service-sites".to_owned())
            .spawn(move || watch.run())?;
        let socket = folder.join(SOCKET_NAME);
        Ok(Some(Self {
            _filter: SiteFilter::start(&socket, live.clone())?,
            _runs: runs,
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
    }
}

/// Which file `config.toml` is, and when it changed. `None` without one.
type Stamp = Option<(u64, u64, u64, [i64; 4])>;

/// Keeps the sites of one service to what `config.toml` lists.
struct Watch {
    paths: XdgPaths,
    found: Arc<Found>,
    live: LiveSites,
    /// Closes with the service.
    ends: Receiver<()>,
}

impl Watch {
    fn run(self) {
        let mut applied = None;
        let mut said = String::new();
        loop {
            // Taken first, so that a change while it is read counts again.
            let stamp = stamp(&self.paths.config_file());
            if applied != Some(stamp) {
                match self.apply(DISK_LIMIT) {
                    Ok(()) => {
                        applied = Some(stamp);
                        said.clear();
                    }
                    // As in a window, what counted before goes on. It is read
                    // again even if it doesn't change: the disk can be at
                    // fault.
                    Err(why) if why == said => {}
                    Err(why) => {
                        note(&format!("the sites stay as they are: {why}"));
                        said = why;
                    }
                }
            }
            if self.ends.recv_timeout(LOOK_EVERY) != Err(RecvTimeoutError::Timeout) {
                return;
            }
        }
    }

    /// Takes the sites away that aren't listed any more.
    ///
    /// # Errors
    /// Why `config.toml` can't be used.
    fn apply(&self, limit: Duration) -> Result<(), String> {
        let (paths, found) = (self.paths.clone(), Arc::clone(&self.found));
        take_away(&self.live, limit, move || {
            let (config, _) = RuviConfig::load_for_reload_warnings(&paths)?;
            Ok(found.sites_left(&config))
        })
    }
}

/// Leaves `live` the sites that `ask` tells. While that takes longer than
/// `limit` there are none: the user may have taken one away.
fn take_away(
    live: &LiveSites,
    limit: Duration,
    ask: impl FnOnce() -> Result<BTreeSet<Site>, String> + Send + 'static,
) -> Result<(), String> {
    let (tell, told) = mpsc::channel();
    let thread = std::thread::Builder::new().name("service-sites-disk".to_owned());
    let started = thread.spawn(move || tell.send(ask()));
    started.map_err(|err| err.to_string())?;
    let left = told.recv_timeout(limit).or_else(|_| {
        note("the disk doesn't tell which sites are left, so there are none until it does");
        live.set(BTreeSet::new(), None);
        told.recv()
    });
    let left = left.map_err(|_| "Ruvi failed to read it".to_owned())??;
    live.set(left, None);
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Why: a folder on a network that hangs must not keep a site open that
    /// the user took away.
    #[test]
    fn a_disk_that_hangs_leaves_no_site_until_it_answers() {
        let sites = BTreeSet::from(["a.example.com".parse().unwrap()]);
        let live = LiveSites::new(sites.clone(), None);
        let (answer, disk) = mpsc::channel();
        let asked = {
            let live = live.clone();
            let ask = move || disk.recv().unwrap();
            std::thread::spawn(move || take_away(&live, Duration::from_millis(20), ask))
        };
        while !live.allowed().is_empty() {
            std::thread::sleep(Duration::from_millis(5));
        }
        answer.send(Ok(sites.clone())).unwrap();
        asked.join().unwrap().unwrap();
        assert_eq!(live.allowed(), sites);

        let wrong = take_away(&live, DISK_LIMIT, || Err("a typo".to_owned()));
        assert_eq!(wrong, Err("a typo".to_owned()));
        assert_eq!(live.allowed(), sites);
    }
}
