//! The sites of one plugin, as `config.toml` lists them right now.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use ruvi_core::site::Site;

#[cfg(unix)]
use super::request::Target;

/// Ends one open tunnel.
type Close = Box<dyn Fn() + Send>;
/// Tells the user what a plugin tried to reach.
type Tell = Arc<dyn Fn(&str) + Send + Sync>;

/// Most refusals the user is told about. The plugin picks what it asks for,
/// and neither the messages nor the log may grow with it.
#[cfg(unix)]
const MAX_TOLD: usize = 32;

#[derive(Default)]
struct State {
    sites: BTreeSet<Site>,
    blocked: Option<String>,
    /// The sites that `blocked` named when the plugin was registered.
    named: BTreeSet<Site>,
    tell: Option<Tell>,
    /// What the user was told that the plugin tried to reach.
    #[cfg(unix)]
    told: BTreeSet<String>,
    /// No site comes back ([`LiveSites::close`]).
    closed: bool,
    tunnels: BTreeMap<u64, (Site, Close)>,
    /// Only the filter, which is Unix, opens tunnels.
    #[cfg(unix)]
    next: u64,
}

impl State {
    fn replace(&mut self, sites: BTreeSet<Site>, blocked: Option<String>) {
        self.tunnels.retain(|_, (site, close)| {
            let kept = sites.contains(site);
            if !kept {
                close();
            }
            kept
        });
        self.sites = sites;
        self.blocked = blocked;
    }
}

/// The sites a plugin reaches, shared by Ruvi and the plugin's filter, so
/// that saving `config.toml` changes them without a restart. Clones are the
/// same list.
#[derive(Clone, Default)]
pub struct LiveSites(Arc<Mutex<State>>);

impl LiveSites {
    /// The `sites` allowed, and what to tell the user about the ones the
    /// plugin asks for that stay `blocked`.
    #[must_use]
    pub fn new(sites: BTreeSet<Site>, blocked: Option<String>) -> Self {
        let live = Self::default();
        live.set(sites, blocked);
        live
    }

    /// Replaces the list. Open tunnels to a site no longer on it are closed.
    /// After [`close`](Self::close) it does nothing.
    pub fn set(&self, sites: BTreeSet<Site>, blocked: Option<String>) {
        let mut state = self.lock();
        if !state.closed {
            state.replace(sites, blocked);
        }
    }

    /// Takes every site away for good, with the open tunnels. A connection to
    /// the filter can outlive the program it was for.
    pub fn close(&self) {
        let mut state = self.lock();
        state.replace(BTreeSet::new(), None);
        state.closed = true;
    }

    /// Leaves out of what the user is told each `site` that the message about
    /// blocked ones already names: that one says how to allow it.
    pub fn already_named(&self, sites: BTreeSet<Site>) {
        self.lock().named = sites;
    }

    /// Calls `tell` with what the filter turns away from now on.
    pub fn on_refused(&self, tell: impl Fn(&str) + Send + Sync + 'static) {
        self.lock().tell = Some(Arc::new(tell));
    }

    /// Tells the user once that the plugin tried to reach `target`, up to
    /// [`MAX_TOLD`] times in all, also when the plugin starts again.
    #[cfg(unix)]
    pub(super) fn refused(&self, target: &Target) {
        let (what, tell) = {
            let mut state = self.lock();
            let named = matches!(target, Target::Site(site) if state.named.contains(site));
            let what = target.to_string();
            let done = state.closed || named || state.told.len() >= MAX_TOLD;
            if done || !state.told.insert(what.clone()) {
                return;
            }
            let last = state.told.len() == MAX_TOLD;
            let more = if last {
                "; Ruvi won't list any more"
            } else {
                ""
            };
            (format!("{what}{more}"), state.tell.clone())
        };
        if let Some(tell) = tell {
            tell(&what);
        }
    }

    #[must_use]
    pub fn allowed(&self) -> BTreeSet<Site> {
        self.lock().sites.clone()
    }

    #[must_use]
    pub fn blocked(&self) -> Option<String> {
        self.lock().blocked.clone()
    }

    /// Records a tunnel to `site` while the returned value lives; `None` when
    /// the site left the list since the request was read.
    #[cfg(unix)]
    pub(super) fn open_tunnel(&self, site: &Site, close: Close) -> Option<OpenTunnel> {
        let mut state = self.lock();
        if !state.sites.contains(site) {
            return None;
        }
        state.next += 1;
        let id = state.next;
        state.tunnels.insert(id, (site.clone(), close));
        Some(OpenTunnel {
            sites: self.clone(),
            id,
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // Nothing here can leave the state half changed.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Forgets its tunnel when dropped.
#[cfg(unix)]
pub(super) struct OpenTunnel {
    sites: LiveSites,
    id: u64,
}

#[cfg(unix)]
impl Drop for OpenTunnel {
    fn drop(&mut self) {
        self.sites.lock().tunnels.remove(&self.id);
    }
}

impl fmt::Debug for LiveSites {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = self.lock();
        f.debug_struct("LiveSites")
            .field("sites", &state.sites)
            .field("blocked", &state.blocked)
            .finish_non_exhaustive()
    }
}

impl PartialEq for LiveSites {
    fn eq(&self, other: &Self) -> bool {
        self.allowed() == other.allowed() && self.blocked() == other.blocked()
    }
}
