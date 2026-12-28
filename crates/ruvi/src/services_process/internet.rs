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
use std::time::{Duration, Instant};

use ruvi_core::site::Site;
use ruvi_protocols::site_filter::{LiveSites, OnDenied, SiteFilter};

use super::server::note;
use crate::config::{RuviConfig, XdgPaths};
use crate::service::Found;

/// File name of the filter's socket, beside the one of the service.
const SOCKET_NAME: &str = "sites.sock";
/// How often `config.toml` is looked at while a service has sites. No event of
/// the system tells every change, such as one behind a link or on a network.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// How often all is read again even so: a link on the way to a folder in
/// `projects` can lead elsewhere, or a disk may have hidden it for a moment.
const LOOK_WHOLE_EVERY: Duration = Duration::from_secs(10);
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
        let blocked = found.blocked_sites(None, &sites);
        if let Some(ref message) = blocked {
            note_blocked(found.plugin(), message);
        }
        if sites.is_empty() {
            return Ok(None);
        }
        let live = LiveSites::new(sites, blocked.clone());
        let (runs, ends) = mpsc::channel();
        let watch = Watch {
            paths: paths.clone(),
            found: Arc::new(found.clone()),
            live: live.clone(),
            last_blocked: blocked,
            ends,
        };
        // One for each service: the disk of one can hang.
        std::thread::Builder::new()
            .name("service-sites".to_owned())
            .spawn(move || watch.run())?;
        let socket = folder.join(SOCKET_NAME);
        let plugin = found.plugin().to_owned();
        let on_denied: OnDenied = Arc::new(move |host| {
            note(&format!("{plugin}: blocked site {host}"));
        });
        Ok(Some(Self {
            _filter: SiteFilter::start_with_denial(&socket, live.clone(), Some(on_denied))?,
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

/// The sites that are left by the file with this stamp, and any blocked-site
/// notice. `None` when nothing has to be looked at.
type Look = Result<Option<(Stamp, BTreeSet<Site>, Option<String>)>, String>;

/// Keeps the sites of one service to what `config.toml` lists.
struct Watch {
    paths: XdgPaths,
    found: Arc<Found>,
    live: LiveSites,
    /// Last blocked-site message logged for this service.
    last_blocked: Option<String>,
    /// Closes with the service.
    ends: Receiver<()>,
}

impl Watch {
    fn run(self) {
        let mut applied = None;
        let mut again = Instant::now();
        let mut said = String::new();
        let mut last_blocked = self.last_blocked;
        loop {
            let known = applied.filter(|_| Instant::now() < again);
            let (paths, found) = (self.paths.clone(), Arc::clone(&self.found));
            match within(&self.live, DISK_LIMIT, move || look(&paths, &found, known)) {
                Ok(None) => {}
                Ok(Some((stamp, left, blocked))) => {
                    self.live.set(left, blocked.clone());
                    if blocked != last_blocked {
                        if let Some(ref message) = blocked {
                            note_blocked(self.found.plugin(), message);
                        }
                        last_blocked = blocked;
                    }
                    applied = Some(stamp);
                    again = Instant::now() + LOOK_WHOLE_EVERY;
                    said.clear();
                }
                // It is read again even if it doesn't change: the disk can be
                // at fault.
                Err(why) => {
                    applied = None;
                    if why != said {
                        note(&format!("cannot tell which sites are left: {why}"));
                        said = why;
                    }
                }
            }
            if self.ends.recv_timeout(LOOK_EVERY) != Err(RecvTimeoutError::Timeout) {
                return;
            }
        }
    }
}

/// Reads which sites are left, unless `config.toml` is still the one `known`.
fn look(paths: &XdgPaths, found: &Found, known: Option<Stamp>) -> Look {
    // Taken first, so that a change while it is read counts again.
    let stamp = stamp(&paths.config_file());
    if known == Some(stamp) {
        return Ok(None);
    }
    let config = RuviConfig::look(paths)?;
    let left = found.sites_left(&config);
    let blocked = found.blocked_sites(Some(&config), &left);
    Ok(Some((stamp, left, blocked)))
}

fn note_blocked(plugin: &str, message: &str) {
    let line = message.lines().collect::<Vec<_>>().join(" ");
    note(&format!("{plugin}: {line}"));
}

/// What `look` finds. While that takes longer than `limit`, or when it can't
/// be done at all, `live` has no site: the user may have taken one away. A late answer is an old one, so it
/// only says to look again.
fn within(live: &LiveSites, limit: Duration, look: impl FnOnce() -> Look + Send + 'static) -> Look {
    let (tell, told) = mpsc::channel();
    let thread = std::thread::Builder::new().name("service-sites-disk".to_owned());
    let started = thread.spawn(move || tell.send(look()));
    if let Err(err) = started {
        live.set(BTreeSet::new(), None);
        return Err(err.to_string());
    }
    match told.recv_timeout(limit) {
        Ok(found) => found,
        Err(RecvTimeoutError::Disconnected) => {
            live.set(BTreeSet::new(), None);
            Err("Ruvi failed to read them".to_owned())
        }
        Err(RecvTimeoutError::Timeout) => {
            live.set(BTreeSet::new(), None);
            note("the disk doesn't tell which sites are left, so there are none until it does");
            let _ = told.recv();
            Err("the disk answers again".to_owned())
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Why: a folder on a network that hangs must not keep a site open that
    /// the user took away.
    #[test]
    fn a_disk_that_hangs_leaves_no_site_and_a_late_answer_doesnt_count() {
        let sites = BTreeSet::from(["a.example.com".parse().unwrap()]);
        let live = LiveSites::new(sites.clone(), None);
        let (answer, disk) = mpsc::channel();
        let asked = {
            let live = live.clone();
            let look = move || disk.recv().unwrap();
            std::thread::spawn(move || within(&live, Duration::from_millis(20), look))
        };
        while !live.allowed().is_empty() {
            std::thread::sleep(Duration::from_millis(5));
        }
        // What it read before it hung may have changed since.
        answer.send(Ok(Some((None, sites.clone(), None)))).unwrap();
        assert!(asked.join().unwrap().is_err());
        assert_eq!(live.allowed(), BTreeSet::new());

        let found = Ok(Some((None, sites, None)));
        let answer = found.clone();
        assert_eq!(within(&live, DISK_LIMIT, move || answer), found);
    }

    #[test]
    fn a_look_that_fails_leaves_no_site() {
        let sites = BTreeSet::from(["a.example.com".parse().unwrap()]);
        let live = LiveSites::new(sites, None);
        assert!(within(&live, DISK_LIMIT, || panic!("a look that fails")).is_err());
        assert_eq!(live.allowed(), BTreeSet::new());
    }

    #[test]
    fn blocked_sites_computed_on_start_and_reload() {
        use std::os::unix::fs::PermissionsExt as _;

        use ruvi_core::sandbox::ProjectRoot;

        use crate::service::Services;
        use crate::service::tests::SERVICE_TABLES;

        let tmp = tempfile::tempdir().unwrap();
        let paths = XdgPaths::from_dirs(
            tmp.path().join("config"),
            tmp.path().join("data"),
            tmp.path().join("state"),
        );
        let project = tmp.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&paths.config_dir).unwrap();

        let rev = "0123456789012345678901234567890123456789";
        let pkg = paths.plugins_dir().join("demo");
        let bin = pkg.join("source/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let program = bin.join("demod");
        std::fs::write(&program, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(
            pkg.join("installed.toml"),
            format!(
                "format = 1\nname = \"demo\"\nurl = \"https://example.com/demo\"\nrev = \"{rev}\"\n"
            ),
        )
        .unwrap();
        std::fs::write(
            pkg.join("source/ruvi-plugin.toml"),
            format!(
                "[plugin]\nname = \"demo\"\nversion = \"0.1.0\"\nprotocol = 1\n\
                 [run]\ncommand = [\"bin/run.sh\"]\n\
                 [permissions]\nsites = [\"a.example.com\", \"b.example.com\"]\n\
                 {SERVICE_TABLES}"
            ),
        )
        .unwrap();
        let write_cfg = |sites: &str| {
            std::fs::write(
                paths.config_file(),
                format!(
                    "config_version = 6\n[plugin.demo]\nurl = \"https://example.com/demo\"\n\
                     rev = \"{rev}\"\nsites = [{sites}]\n\
                     [plugin.demo.service]\nallow = [\"project-read\", \"exec\"]\n"
                ),
            )
            .unwrap();
        };
        write_cfg("\"a.example.com\"");

        let found = Services::new(paths.clone())
            .find("demo", &ProjectRoot::new(&project), None)
            .unwrap();
        // At startup, `b.example.com` is requested by the manifest but not allowed.
        let initial = found.blocked_sites(None, &found.access.sites).unwrap();
        assert!(initial.contains("b.example.com"), "{initial}");
        assert!(!initial.contains("a.example.com.\n"), "{initial}");

        // On reload, revoking `a.example.com` reports both sites as blocked.
        write_cfg("");
        let (_, left, blocked) = look(&paths, &found, None).unwrap().unwrap();
        assert!(left.is_empty());
        let blocked = blocked.expect("revoked sites produce a blocked message");
        assert!(blocked.contains("a.example.com"), "{blocked}");
        assert!(blocked.contains("b.example.com"), "{blocked}");
    }
}
