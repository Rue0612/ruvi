//! The services at work, shared by the threads of the process.

use std::collections::BTreeMap;
use std::io::{self, PipeReader, PipeWriter, Write as _};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use rustix::io::ioctl_fionbio;
use ruvi_core::packages::service_access::ServiceAccess;

/// A plugin and the key of a project.
pub(super) type Key = (String, String);

/// Where a service stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// It doesn't take connections yet.
    Starting,
    Ready,
    /// It takes no more, and other processes of it can still be there.
    Ending,
}

#[derive(Debug)]
struct Entry {
    phase: Phase,
    version: String,
    access: ServiceAccess,
    /// The name of the project's folder.
    project: String,
    /// Whether it is at work. `None` until it said so once.
    working: Option<bool>,
    /// The service has to end once this is closed.
    end: Option<PipeWriter>,
}

#[derive(Debug, Default)]
struct Inner {
    services: BTreeMap<Key, Entry>,
    /// The plugins that somebody is removing.
    held: BTreeMap<String, usize>,
    /// The requests that aren't answered yet.
    requests: usize,
    /// Why the last service ended, when the user should know and doesn't yet.
    ends: BTreeMap<Key, String>,
    /// The user asked to quit: nothing starts, and no window keeps it.
    quitting: bool,
}

/// What a project with a service is at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Project {
    pub name: String,
    pub state: ProjectState,
}

/// From the least to the most that must not be missed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum ProjectState {
    Idle,
    /// A service that never says whether it works.
    Running,
    Working,
}

/// Every service of this process, and who waits for what.
#[derive(Debug)]
pub(super) struct Table {
    inner: Mutex<Inner>,
    changed: Condvar,
    /// Wakes the main loop when nothing is left.
    wake: PipeWriter,
}

/// What came of [`Table::claim`].
#[derive(Debug)]
pub(super) enum Claim {
    /// Nobody runs it: the caller starts it. The pipe closes when it has to
    /// end.
    Free(Slot, PipeReader),
    /// It runs. `true` when what is installed or allowed changed since.
    Runs(bool),
    /// Another thread starts or ends it.
    Busy,
    /// Its plugin is being removed.
    Held,
    /// The user asked to quit.
    Quitting,
}

impl Table {
    /// An empty one, and what the main loop waits on.
    pub(super) fn new() -> io::Result<(Arc<Self>, PipeReader)> {
        let (woken, wake) = io::pipe()?;
        for end in [&woken as &dyn std::os::fd::AsFd, &wake] {
            ioctl_fionbio(end.as_fd(), true)?;
        }
        let table = Self {
            inner: Mutex::default(),
            changed: Condvar::new(),
            wake,
        };
        Ok((Arc::new(table), woken))
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // Nothing here can leave the table half changed.
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut Inner)) {
        change(&mut self.lock());
        self.changed.notify_all();
        // A full pipe wakes the main loop too.
        let _ = (&self.wake).write(&[0]);
    }

    /// Whether no service is there and no request waits.
    pub(super) fn is_idle(&self) -> bool {
        let inner = self.lock();
        inner.services.is_empty() && inner.requests == 0
    }

    /// Counts a request until the returned value is dropped.
    pub(super) fn enter(self: &Arc<Self>) -> Asked {
        self.change(|inner| inner.requests += 1);
        Asked(Arc::clone(self))
    }

    /// Takes the place of the service `key`, if nobody has it.
    pub(super) fn claim(
        self: &Arc<Self>,
        key: &Key,
        version: &str,
        access: &ServiceAccess,
    ) -> io::Result<Claim> {
        let mut inner = self.lock();
        if inner.quitting {
            return Ok(Claim::Quitting);
        }
        if inner.held.contains_key(&key.0) {
            return Ok(Claim::Held);
        }
        if let Some(entry) = inner.services.get(key) {
            return Ok(match entry.phase {
                Phase::Ready => {
                    Claim::Runs(entry.version != version || !is_same(&entry.access, access))
                }
                Phase::Starting | Phase::Ending => Claim::Busy,
            });
        }
        let (ends, end) = io::pipe()?;
        let entry = Entry {
            phase: Phase::Starting,
            version: version.to_owned(),
            access: access.clone(),
            project: String::new(),
            working: None,
            end: Some(end),
        };
        inner.services.insert(key.clone(), entry);
        let slot = Slot {
            table: Arc::clone(self),
            key: key.clone(),
        };
        Ok(Claim::Free(slot, ends))
    }

    /// The projects with a service that takes connections, one row each.
    pub(super) fn projects(&self) -> Vec<Project> {
        projects_of(&self.lock())
    }

    /// Waits until [`Self::projects`] is no longer `seen`, and returns it.
    pub(super) fn next_projects(&self, seen: &[Project]) -> Vec<Project> {
        let mut inner = self.lock();
        loop {
            let now = projects_of(&inner);
            if now != seen {
                return now;
            }
            let waited = self.changed.wait(inner);
            inner = waited.unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Ends every service, and lets none start.
    pub(super) fn quit(&self) {
        self.change(|inner| {
            inner.quitting = true;
            for entry in inner.services.values_mut() {
                entry.end = None;
            }
        });
    }

    /// Whether [`Self::quit`] was called and nothing is left.
    pub(super) fn has_quit(&self) -> bool {
        let inner = self.lock();
        inner.quitting && inner.services.is_empty() && inner.requests == 0
    }

    /// Why the last service of `key` ended, for the user, the first time only.
    pub(super) fn take_end(&self, key: &Key) -> Option<String> {
        self.lock().ends.remove(key)
    }

    /// Waits until `key` is neither starting nor ending. Returns whether that
    /// happened before `end`.
    pub(super) fn settle(&self, key: &Key, end: Instant) -> bool {
        self.wait(end, |inner| {
            let entry = inner.services.get(key);
            entry.is_none_or(|entry| entry.phase == Phase::Ready)
        })
    }

    /// The versions of `plugin`'s service that are at work.
    pub(super) fn versions(&self, plugin: &str) -> Vec<String> {
        let inner = self.lock();
        let of_plugin = inner.services.iter().filter(|(key, _)| key.0 == plugin);
        of_plugin.map(|(_, entry)| entry.version.clone()).collect()
    }

    /// Ends the services of `plugin`, and lets none start until the returned
    /// value is dropped. `None` when one is still there at `end`.
    pub(super) fn hold(self: &Arc<Self>, plugin: &str, end: Instant) -> Option<Hold> {
        self.change(|inner| {
            *inner.held.entry(plugin.to_owned()).or_default() += 1;
            for (key, entry) in &mut inner.services {
                if key.0 == plugin {
                    entry.end = None;
                }
            }
        });
        let hold = Hold(Arc::clone(self), plugin.to_owned());
        let gone = |inner: &Inner| !inner.services.keys().any(|key| key.0 == plugin);
        self.wait(end, gone).then_some(hold)
    }

    fn wait(&self, end: Instant, done: impl Fn(&Inner) -> bool) -> bool {
        let mut inner = self.lock();
        while !done(&inner) {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            let waited = self.changed.wait_timeout(inner, left);
            inner = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
        true
    }
}

fn projects_of(inner: &Inner) -> Vec<Project> {
    let mut projects = BTreeMap::<(&str, &str), ProjectState>::new();
    let ready = inner
        .services
        .iter()
        .filter(|(_, e)| e.phase == Phase::Ready);
    for ((_, key), entry) in ready {
        let state = match entry.working {
            Some(true) => ProjectState::Working,
            Some(false) => ProjectState::Idle,
            None => ProjectState::Running,
        };
        let row = projects.entry((&entry.project, key)).or_insert(state);
        *row = (*row).max(state);
    }
    let rows = projects.into_iter().map(|((name, _), state)| Project {
        name: name.to_owned(),
        state,
    });
    rows.collect()
}

/// Whether both give a service the same.
fn is_same(a: &ServiceAccess, b: &ServiceAccess) -> bool {
    a.granted == b.granted
        && a.sites == b.sites
        && a.limits == b.limits
        && a.env == b.env
        && a.config == b.config
}

/// The place of one service in the table, until everything of it is gone.
#[derive(Debug)]
pub(super) struct Slot {
    table: Arc<Table>,
    key: Key,
}

impl Slot {
    pub(super) fn plugin(&self) -> &str {
        &self.key.0
    }

    /// The name of its project's folder.
    pub(super) fn named(&self, project: &str) {
        self.update(|entry| project.clone_into(&mut entry.project));
    }

    /// Whether it is at work.
    pub(super) fn working(&self, working: bool) {
        self.update(|entry| entry.working = Some(working));
    }

    /// Keeps `why` it ended, for [`Table::take_end`].
    pub(super) fn ended_for(&self, why: String) {
        self.table.lock().ends.insert(self.key.clone(), why);
    }

    /// The service takes connections now.
    pub(super) fn ready(&self) {
        self.set(Phase::Ready);
    }

    /// The service takes no more connections.
    pub(super) fn ending(&self) {
        self.set(Phase::Ending);
    }

    fn set(&self, phase: Phase) {
        self.update(|entry| entry.phase = phase);
    }

    fn update(&self, update: impl FnOnce(&mut Entry)) {
        self.table.change(|inner| {
            if let Some(entry) = inner.services.get_mut(&self.key) {
                update(entry);
            }
        });
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.table.change(|inner| {
            inner.services.remove(&self.key);
        });
    }
}

/// A request that isn't answered yet.
#[derive(Debug)]
pub(super) struct Asked(Arc<Table>);

impl Drop for Asked {
    fn drop(&mut self) {
        self.0.change(|inner| inner.requests -= 1);
    }
}

/// Keeps a plugin's services from starting.
#[derive(Debug)]
pub(super) struct Hold(Arc<Table>, String);

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.change(|inner| {
            if let Some(count) = inner.held.get_mut(&self.1) {
                *count -= 1;
                if *count == 0 {
                    inner.held.remove(&self.1);
                }
            }
        });
    }
}

#[cfg(test)]
#[path = "table_tests.rs"]
pub(super) mod tests;
