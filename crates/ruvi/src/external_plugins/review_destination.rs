//! Cached, non-blocking pull request destination discovery.
//!
//! `Destination::find` spawns Git subprocesses, so main-thread review commands
//! and plugin RPCs never call it synchronously. Instead they consult this cache
//! (invalidated by `.git` metadata changes or a short TTL) and enqueue a
//! deduplicated [`DestinationProbe`] to run on a background thread.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use ruvi_core::pull_request::Destination;
use ruvi_core::review::ReviewSession;
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::{ReviewProposeParams, ReviewUpdateParams};
use ruvi_protocols::plugin_host::HostCall;

use super::host_ui::PluginUi;
use super::review_actions::ReviewAt;
use super::review_pull::{Earlier, PullRequest, accepted};
use super::roots::Root;

/// Result of checking whether a continuing review's destination is cached.
#[derive(Debug)]
pub(super) enum EarlierLookup {
    Ready(Result<Option<Box<Earlier>>, ResponseError>),
    Pending(PathBuf),
}

/// Result of resolving a review's pull request against the destination cache.
#[derive(Debug)]
pub(super) enum PullLookup {
    Ready(Option<Box<PullRequest>>),
    Pending(PathBuf),
}

/// Result of looking up a folder in [`DestinationProbes`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CacheLookup {
    Hit(Box<Destination>),
    Absent,
    Miss,
}

/// Status line message shown on a cold cache miss during `review.finish` or
/// `:reviewtitle`.
pub(super) const CHECKING_DESTINATION: &str = "Checking pull request destination…";

/// Maximum age of a cached destination entry before it is re-probed.
const CACHE_TTL: Duration = Duration::from_secs(30);

/// Metadata fingerprint of one Git state file.
#[derive(Clone, Debug, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    ctime_sec: i64,
    #[cfg(unix)]
    ctime_nsec: i64,
    #[cfg(unix)]
    ino: u64,
}

impl FileStamp {
    fn of(path: &Path) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            Some(Self {
                len: meta.len(),
                modified: meta.modified().ok(),
                ctime_sec: meta.ctime(),
                ctime_nsec: meta.ctime_nsec(),
                ino: meta.ino(),
            })
        }
        #[cfg(not(unix))]
        {
            Some(Self {
                len: meta.len(),
                modified: meta.modified().ok(),
            })
        }
    }
}

/// Fast, subprocess-free fingerprint of the Git files that affect
/// [`Destination::find`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct GitStamp {
    git_dir: Option<PathBuf>,
    config: Option<FileStamp>,
    head: Option<FileStamp>,
    packed_refs: Option<FileStamp>,
    origin_head: Option<FileStamp>,
}

impl GitStamp {
    /// Captures the current metadata of `.git/config`, `.git/HEAD`,
    /// `.git/packed-refs`, and `.git/refs/remotes/origin/HEAD` for `folder`.
    pub(crate) fn of(folder: &Path) -> Self {
        let Some(git_dir) = locate_git_dir(folder) else {
            return Self::default();
        };
        Self {
            config: FileStamp::of(&git_dir.join("config")),
            head: FileStamp::of(&git_dir.join("HEAD")),
            packed_refs: FileStamp::of(&git_dir.join("packed-refs")),
            origin_head: FileStamp::of(&git_dir.join("refs/remotes/origin/HEAD")),
            git_dir: Some(git_dir),
        }
    }
}

/// Walks ancestors of `folder` looking for `.git` without spawning Git.
fn locate_git_dir(folder: &Path) -> Option<PathBuf> {
    for ancestor in folder.ancestors() {
        let dot_git = ancestor.join(".git");
        let Ok(meta) = std::fs::metadata(&dot_git) else {
            continue;
        };
        if meta.is_dir() {
            return Some(dot_git);
        }
        if meta.is_file() {
            return parse_gitfile(&dot_git, ancestor);
        }
    }
    None
}

/// Parses a `gitdir: <path>` file (bounded to 512 bytes) relative to `base`.
fn parse_gitfile(dot_git: &Path, base: &Path) -> Option<PathBuf> {
    let mut file = std::fs::File::open(dot_git).ok()?;
    let mut buf = [0_u8; 512];
    let n = file.read(&mut buf).ok()?;
    let text = std::str::from_utf8(&buf[..n]).ok()?;
    let target = text
        .lines()
        .next()?
        .trim_end_matches('\r')
        .strip_prefix("gitdir:")?
        .trim();
    if target.is_empty() {
        return None;
    }
    let path = Path::new(target);
    Some(if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    })
}

/// Background destination probe job for a canonical root path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DestinationProbe {
    root: PathBuf,
}

impl DestinationProbe {
    /// Runs [`Destination::find`] on a worker thread and records the metadata
    /// stamp captured *before* running Git so concurrent edits invalidate the
    /// result on the next lookup.
    #[must_use]
    pub(crate) fn run(self) -> DestinationFound {
        let stamp = GitStamp::of(&self.root);
        let destination = Destination::find(&self.root);
        DestinationFound {
            root: self.root,
            destination,
            stamp,
        }
    }
}

/// Result delivered back to the UI thread via `AppEvent::DestinationFound`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DestinationFound {
    pub(crate) root: PathBuf,
    pub(crate) destination: Option<Destination>,
    pub(crate) stamp: GitStamp,
}

/// A review finish or retitle waiting for a cold destination probe to finish.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PendingFinishTarget {
    pub(super) review: ReviewAt,
    pub(super) root: PathBuf,
    pub(super) after_last: bool,
}

/// Payload of a `review/propose` or `review/update` RPC deferred on a cold
/// destination cache miss.
#[derive(Debug)]
pub(super) enum DeferredReviewKind {
    Propose(ReviewProposeParams),
    Update(ReviewUpdateParams),
}

/// Reply channel for a deferred review RPC.
#[derive(Debug)]
pub(super) enum ReviewReply {
    Host(HostCall),
    #[cfg(test)]
    Test(
        std::sync::mpsc::Sender<Result<serde_json::Value, ruvi_protocols::jsonrpc::ResponseError>>,
    ),
}

impl ReviewReply {
    pub(super) fn respond(
        self,
        result: Result<serde_json::Value, ruvi_protocols::jsonrpc::ResponseError>,
    ) {
        match self {
            Self::Host(call) => call.respond(result),
            #[cfg(test)]
            Self::Test(tx) => {
                let _ = tx.send(result);
            }
        }
    }
}

/// An external plugin review RPC waiting for its canonical root destination.
#[derive(Debug)]
pub(super) struct DeferredReviewCall {
    pub(super) plugin: String,
    pub(super) reply: ReviewReply,
    pub(super) kind: DeferredReviewKind,
    pub(super) roots: Vec<Root>,
    pub(super) root: PathBuf,
}

#[derive(Clone, Debug)]
struct CachedDestination {
    destination: Option<Destination>,
    stamp: GitStamp,
    at: Instant,
}

/// Per-root destination cache and deduplicated background probe queue.
#[derive(Clone, Debug, Default)]
pub(super) struct DestinationProbes {
    cache: BTreeMap<PathBuf, CachedDestination>,
    in_flight: BTreeSet<PathBuf>,
    wanted: Vec<PathBuf>,
    pending_finish: Option<PendingFinishTarget>,
    resumed_finish: Option<PendingFinishTarget>,
}

impl DestinationProbes {
    /// Normalizes `folder` to its canonical path key when available.
    pub(super) fn canonical_key(folder: &Path) -> PathBuf {
        folder
            .canonicalize()
            .unwrap_or_else(|_| folder.to_path_buf())
    }

    /// Returns the cached destination for `folder` if present,
    /// within [`CACHE_TTL`], and matching the current [`GitStamp`].
    pub(super) fn get(&self, folder: &Path) -> CacheLookup {
        let key = Self::canonical_key(folder);
        let stamp = GitStamp::of(&key);
        if stamp.git_dir.is_none() {
            return CacheLookup::Absent;
        }
        let Some(entry) = self.cache.get(&key) else {
            return CacheLookup::Miss;
        };
        if entry.at.elapsed() >= CACHE_TTL || stamp != entry.stamp {
            return CacheLookup::Miss;
        }
        match &entry.destination {
            Some(dest) => CacheLookup::Hit(Box::new(dest.clone())),
            None => CacheLookup::Absent,
        }
    }

    /// Enqueues a background probe for `folder` if one is not already in flight
    /// for its canonical root, returning that canonical key.
    pub(super) fn request_probe(&mut self, folder: &Path) -> PathBuf {
        let key = Self::canonical_key(folder);
        if self.in_flight.insert(key.clone()) {
            self.wanted.push(key.clone());
        }
        key
    }

    /// Triggers background pre-resolution for `folder` when it is not freshly
    /// cached.
    pub(super) fn prefetch(&mut self, folder: &Path) {
        if !folder.as_os_str().is_empty() && matches!(self.get(folder), CacheLookup::Miss) {
            let _ = self.request_probe(folder);
        }
    }

    /// Drains queued background probes for the event loop to spawn.
    pub(super) fn take_wanted(&mut self) -> Vec<DestinationProbe> {
        self.wanted
            .drain(..)
            .map(|root| DestinationProbe { root })
            .collect()
    }

    /// Records the result of a background probe and marks any waiting finish
    /// target for the same canonical root ready to resume.
    pub(super) fn complete(&mut self, found: DestinationFound) {
        self.in_flight.remove(&found.root);
        self.cache.insert(
            found.root.clone(),
            CachedDestination {
                destination: found.destination,
                stamp: found.stamp,
                at: Instant::now(),
            },
        );
        if self
            .pending_finish
            .as_ref()
            .is_some_and(|pending| pending.root == found.root)
        {
            self.resumed_finish = self.pending_finish.take();
        }
    }

    /// Records a review finish waiting on `root`.
    pub(super) fn set_pending_finish(&mut self, review: ReviewAt, root: PathBuf, after_last: bool) {
        self.pending_finish = Some(PendingFinishTarget {
            review,
            root,
            after_last,
        });
    }

    /// Takes a finish target whose destination probe has completed.
    pub(super) fn take_resumed_finish(&mut self) -> Option<PendingFinishTarget> {
        self.resumed_finish.take()
    }

    /// Drops pending/resumed finish targets for reviews that are no longer open.
    pub(super) fn keep_only_open(&mut self, is_open: impl Fn(&u64) -> bool) {
        if self
            .pending_finish
            .as_ref()
            .is_some_and(|p| !is_open(&p.review.id()))
        {
            self.pending_finish = None;
        }
        if self
            .resumed_finish
            .as_ref()
            .is_some_and(|p| !is_open(&p.review.id()))
        {
            self.resumed_finish = None;
        }
    }

    #[cfg(test)]
    pub(super) fn expire_for_test(&mut self, folder: &Path) {
        let key = Self::canonical_key(folder);
        if let Some(entry) = self.cache.get_mut(&key) {
            entry.at = Instant::now()
                .checked_sub(CACHE_TTL + Duration::from_secs(1))
                .unwrap_or(entry.at);
        }
    }

    #[cfg(test)]
    pub(super) fn in_flight_count(&self) -> usize {
        self.in_flight.len()
    }
}

impl PluginUi {
    /// Drains background destination probes queued by reviews.
    pub(crate) fn take_destination_probes(&mut self) -> Vec<DestinationProbe> {
        self.reviews.destinations.take_wanted()
    }

    /// The pull request that review `id` can become (`review_pull_request`),
    /// using only cached destination metadata.
    pub(super) fn pull_request(&self, id: u64) -> Option<PullRequest> {
        let mut sessions = self.reviews.store().sessions().iter();
        let session = sessions.find(|s| s.id == id)?;
        let CacheLookup::Hit(to) = self.reviews.destinations.get(&session.root) else {
            return None;
        };
        self.pull_request_with(session, *to)
    }

    /// Non-blocking pull request lookup for review `id`. Enqueues a background
    /// probe and returns [`PullLookup::Pending`] on a cold cache miss.
    pub(super) fn pull_request_lookup(&mut self, id: u64) -> PullLookup {
        let Some(session) = self
            .reviews
            .store()
            .sessions()
            .iter()
            .find(|s| s.id == id)
            .cloned()
        else {
            return PullLookup::Ready(None);
        };
        self.pull_request_of_lookup(&session)
    }

    /// Non-blocking pull request lookup for `session`.
    pub(super) fn pull_request_of_lookup(&mut self, session: &ReviewSession) -> PullLookup {
        if !self.reviews.pull_requests || session.read_only || session.list.is_some() {
            return PullLookup::Ready(None);
        }
        let planned = self
            .reviews
            .plans
            .get(&session.id)
            .cloned()
            .unwrap_or_default();
        if !planned.offer || accepted(session).next().is_none() {
            return PullLookup::Ready(None);
        }
        match self.reviews.destinations.get(&session.root) {
            CacheLookup::Hit(to) => {
                PullLookup::Ready(self.pull_request_with(session, *to).map(Box::new))
            }
            CacheLookup::Absent => PullLookup::Ready(None),
            CacheLookup::Miss => {
                PullLookup::Pending(self.reviews.destinations.request_probe(&session.root))
            }
        }
    }
}

#[cfg(test)]
#[path = "review_destination_tests.rs"]
mod tests;
