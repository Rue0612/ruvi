//! What a service has, and whether a path is part of it.

use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use thiserror::Error;

use super::super::places::{Place, Refused};
use super::super::{DEVICE_WRITE_PATHS, SandboxPolicy};

/// Why a service doesn't get the sandbox it asked for. Only names what the
/// service itself wrote.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum NotGranted {
    /// The service doesn't have this right itself.
    #[error("this service may not {right} {}", .path.display())]
    Path {
        /// What it wanted to pass on.
        right: Right,
        /// The path it named.
        path: PathBuf,
    },
    /// A path that isn't absolute, or has `.`, `..` or an empty name in it.
    #[error("not a plain absolute path: {}", .0.display())]
    NotPlain(PathBuf),
    /// Something to mount, or to cover, that isn't there.
    #[error("{} doesn't exist", .0.display())]
    Missing(PathBuf),
    /// A place that belongs to the sandbox itself.
    #[error("nothing can be mounted at {}", .0.display())]
    Reserved(PathBuf),
    /// A writable folder with a protected one too deep in it.
    #[error("{} holds a protected folder: ask for the folders beside it", .0.display())]
    HoldsProtected(PathBuf),
    /// A name or a text that no program can get.
    #[error("not a valid {0}")]
    BadText(&'static str),
    /// Too many paths in one request.
    #[error("too many paths in one request")]
    TooMany,
}

/// A right over a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Right {
    /// Read it.
    Read,
    /// Read and change it.
    Write,
    /// Run programs in it.
    Run,
    /// Create Unix sockets in it.
    Listen,
}

impl std::fmt::Display for Right {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Read => "read",
            Self::Write => "change",
            Self::Run => "run programs in",
            Self::Listen => "create sockets in",
        })
    }
}

/// A path of the service's policy.
#[derive(Clone, Debug)]
struct Grant {
    path: PathBuf,
    /// Where it really was when the service started.
    real: PathBuf,
    /// Which folder it was, for the ones that the service could replace.
    place: Option<Place>,
}

/// Everything one service has. Made before the service starts.
#[derive(Clone, Debug)]
pub struct ServiceGrants {
    read: Vec<Grant>,
    write: Vec<Grant>,
    run: Vec<Grant>,
    listen: Vec<Grant>,
    /// Real paths that stay read-only inside a writable one.
    protected: Vec<PathBuf>,
    /// Real paths that no sandbox of the service sees.
    never: Vec<PathBuf>,
}

/// A granted path, found and opened.
#[derive(Clone, Debug)]
pub(super) struct Found {
    pub real: PathBuf,
    pub place: Place,
}

impl ServiceGrants {
    /// The grants of a service that runs under `policy`. `never` are paths
    /// that it may not pass on, even if it sees them: at least the folder of
    /// its socket to Ruvi, or a program in one of its sandboxes could ask in
    /// its name.
    ///
    /// # Errors
    /// [`Refused`] when a folder is no longer the one `policy` was made for.
    pub fn new(policy: &SandboxPolicy, never: &[PathBuf]) -> Result<Self, Refused> {
        let grants = |paths: &[PathBuf]| -> Result<Vec<Grant>, Refused> {
            let of_the_disk = paths.iter().filter(|path| !is_kernels(path));
            of_the_disk.map(|path| Grant::new(path, policy)).collect()
        };
        let write = grants(&policy.write)?;
        let mut read = grants(&policy.read)?;
        read.extend(write.iter().cloned());
        Ok(Self {
            read,
            write,
            run: grants(&policy.execute)?,
            listen: grants(&policy.listen_local)?,
            protected: policy.protected.iter().map(|p| real(p)).collect(),
            never: never.iter().map(|p| real(p)).collect(),
        })
    }

    /// Finds `path`, which the service wants to pass on with `right`. `None`
    /// when nothing is there.
    pub(super) fn find(&self, path: &Path, right: Right) -> Result<Option<Found>, NotGranted> {
        plain(path)?;
        let refused = || NotGranted::Path {
            right,
            path: path.to_path_buf(),
        };
        // First by name alone, so that the answer to anything else doesn't
        // depend on the disk.
        let grants = self.grants(right);
        let named = grants.iter().filter_map(|grant| grant.below(path));
        let named = named.max_by_key(|(grant, _)| depth(&grant.path));
        let (grant, below) = named.ok_or_else(refused)?;
        let Ok(real) = path.canonicalize() else {
            // Missing, unless a link on the way leads to where that can't be
            // told.
            let real = if below.as_os_str().is_empty() {
                grant.real.clone()
            } else {
                grant.real.join(below)
            };
            return match Place::find(&real) {
                Ok(None) => Ok(None),
                _ => Err(refused()),
            };
        };
        if !self.allows(&real, right) {
            return Err(refused());
        }
        let place = Place::find(&real).ok().flatten().ok_or_else(refused)?;
        Ok(Some(Found { real, place }))
    }

    /// Whether the service has `right` over the real path `real`.
    pub(super) fn allows(&self, real: &Path, right: Right) -> bool {
        let near = |path: &&PathBuf| real.starts_with(path) || path.starts_with(real);
        if self.never.iter().any(|path| near(&path)) {
            return false;
        }
        let holding = self
            .grants(right)
            .iter()
            .filter(|g| real.starts_with(&g.real));
        let Some(grant) = holding.max_by_key(|grant| depth(&grant.real)) else {
            return false;
        };
        let changes = matches!(right, Right::Write | Right::Listen);
        !(changes && self.is_protected(real, grant)) && grant.is_there()
    }

    /// Whether `real`, in `grant`, is in something that stays read-only there.
    fn is_protected(&self, real: &Path, grant: &Grant) -> bool {
        let mut protected = self.protected.iter();
        protected.any(|path| real.starts_with(path) && depth(path) >= depth(&grant.real))
    }

    /// What must stay read-only when the folder `real`, which the service
    /// named `path`, is mounted writable: names in it, and what is there.
    pub(super) fn protected_in(
        &self,
        real: &Path,
        path: &Path,
    ) -> Result<Vec<(PathBuf, Place)>, NotGranted> {
        let mut found = Vec::new();
        for protected in &self.protected {
            let Ok(name) = protected.strip_prefix(real) else {
                continue;
            };
            let outer = |other: &PathBuf| {
                other != protected && other.starts_with(real) && protected.starts_with(other)
            };
            if self.protected.iter().any(outer) {
                continue;
            }
            let refused = || NotGranted::HoldsProtected(path.to_path_buf());
            // The service can't move it out from under its own read-only
            // mount, but it can move a folder that holds it.
            if name.components().count() > 1 {
                return Err(refused());
            }
            if let Some(place) = Place::find(protected).map_err(|_| refused())? {
                found.push((name.to_path_buf(), place));
            }
        }
        Ok(found)
    }

    /// Whether the way from the real folder `root` to `below` in it can lead
    /// somewhere else: through a link that is there, or because the service
    /// could move or replace something on it at any time.
    pub(super) fn leads_away(&self, root: &Path, below: &Path) -> bool {
        let mut real = root.to_path_buf();
        below.components().any(|name| {
            let holding = self.write.iter().filter(|g| real.starts_with(&g.real));
            let grant = holding.max_by_key(|grant| depth(&grant.real));
            let writable = grant.is_some_and(|grant| !self.is_protected(&real, grant));
            real.push(name);
            // A protected one is a mount in the service's own sandbox.
            let changes = writable && !self.protected.contains(&real);
            changes || may_be_link(&real)
        })
    }

    fn grants(&self, right: Right) -> &[Grant] {
        match right {
            Right::Read => &self.read,
            Right::Write => &self.write,
            Right::Run => &self.run,
            Right::Listen => &self.listen,
        }
    }
}

impl Grant {
    fn new(path: &Path, policy: &SandboxPolicy) -> Result<Self, Refused> {
        let grant = Self {
            path: path.to_path_buf(),
            real: real(path),
            place: policy.places.get(path).cloned(),
        };
        if grant.is_there() {
            Ok(grant)
        } else {
            Err(Refused::Link(path.to_path_buf()))
        }
    }

    /// Whether it is still the folder it was.
    fn is_there(&self) -> bool {
        let same = |place: &Place| Place::open(&self.real, false).is_ok_and(|now| now == *place);
        self.place.as_ref().is_none_or(same)
    }

    /// The rest of `path` when it is this one or in it.
    fn below<'a>(&self, path: &'a Path) -> Option<(&Self, &'a Path)> {
        let below = path.strip_prefix(&self.path);
        let below = below.or_else(|_| path.strip_prefix(&self.real)).ok()?;
        Some((self, below))
    }
}

/// Whether `path` is a link, or that can't be told.
fn may_be_link(path: &Path) -> bool {
    match path.symlink_metadata() {
        Ok(meta) => meta.is_symlink(),
        Err(error) => error.kind() != ErrorKind::NotFound,
    }
}

/// Whether `path` is the kernel's, not a file on the disk. `/dev/null` counts
/// as a file: it is also mounted, to cover other files.
fn is_kernels(path: &Path) -> bool {
    let written = DEVICE_WRITE_PATHS.iter().any(|dev| path == Path::new(dev));
    !written && ["/proc", "/dev"].iter().any(|dir| path.starts_with(dir))
}

/// Refuses a path that could mean something else than it says.
pub(super) fn plain(path: &Path) -> Result<(), NotGranted> {
    let text = path.as_os_str().as_encoded_bytes();
    let whole = path.components().collect::<PathBuf>().as_os_str() == path.as_os_str();
    let named = |part: Component| matches!(part, Component::RootDir | Component::Normal(_));
    if path.is_absolute() && whole && path.components().all(named) && !text.contains(&0) {
        Ok(())
    } else {
        Err(NotGranted::NotPlain(path.to_path_buf()))
    }
}

pub(super) fn depth(path: &Path) -> usize {
    path.components().count()
}

/// The real path, also of something that can still appear in a real folder.
fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| {
        let parent = path.parent().and_then(|parent| parent.canonicalize().ok());
        match (parent, path.file_name()) {
            (Some(parent), Some(name)) => parent.join(name),
            _ => path.to_path_buf(),
        }
    })
}
