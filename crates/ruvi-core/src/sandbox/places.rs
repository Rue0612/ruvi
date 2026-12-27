//! The real folders behind a policy's paths.
//!
//! A policy names paths, and a path can lead somewhere else a moment later.
//! So every path a plugin may change, or that is carved out of one, is opened
//! without following a link, and the policy keeps which file that was
//! ([`Place`]). The trampoline compares it with what it finds, inside
//! bubblewrap's mounts too, and doesn't run the plugin when they differ.
//! Links in the user's own path to a project keep working: they are resolved
//! once, when Ruvi opens the project ([`ProjectRoot`]).

use std::fs::File;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use thiserror::Error;

/// How a [`Place`] where nothing exists is written in the arguments.
const ABSENT: &str = "absent";
/// Between the device and the inode in the arguments.
const ID_SEPARATOR: char = ':';

/// Why a path doesn't go into a policy.
#[derive(Debug, Error)]
pub enum Refused {
    /// A link is in the way, or a file where a folder must be.
    #[error("{} is a link, or no longer the same folder", .0.display())]
    Link(PathBuf),
    /// The path could not be opened.
    #[error("cannot open {}: {source}", .path.display())]
    Open {
        /// The path.
        path: PathBuf,
        /// What the system said.
        source: std::io::Error,
    },
    /// Files that decide what plugins may do are there ([`OwnFiles`]).
    #[error("{} holds or is in {name}, which no plugin may change", .place.display())]
    Own {
        /// The place a plugin would change.
        place: PathBuf,
        /// What it holds.
        name: &'static str,
    },
}

/// Which file a path was when the policy was made.
#[derive(Clone, Debug)]
pub struct Place {
    /// Device and inode, or `None` when nothing was there.
    id: Option<(u64, u64)>,
    /// Kept open, so that the system gives the inode to no other file.
    _open: Option<Arc<File>>,
}

impl PartialEq for Place {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Place {}

impl Place {
    const NOTHING: Self = Self {
        id: None,
        _open: None,
    };

    /// Opens `real` without following any link in it.
    fn open(real: &Path, folder: bool) -> Result<Self, Refused> {
        match open_without_links(real) {
            Ok(None) => Err(Refused::Link(real.to_path_buf())),
            Ok(Some((file, meta))) if meta.is_dir() || !folder => Ok(Self {
                id: Some(file_id(&meta)),
                _open: file.map(Arc::new),
            }),
            Ok(Some(_)) => Err(Refused::Link(real.to_path_buf())),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::NOTHING),
            Err(source) => Err(Refused::Open {
                path: real.to_path_buf(),
                source,
            }),
        }
    }

    /// Whether the open `file` is the one that was there.
    ///
    /// # Errors
    /// When the system can't tell which file it is.
    pub fn is(&self, file: &File) -> std::io::Result<bool> {
        Ok(self.id == Some(file_id(&file.metadata()?)))
    }

    /// How it is written in the trampoline's arguments.
    pub(super) fn to_arg(&self) -> String {
        self.id.map_or_else(
            || ABSENT.to_owned(),
            |(device, inode)| format!("{device}{ID_SEPARATOR}{inode}"),
        )
    }

    pub(super) fn parse(arg: &str) -> Option<Self> {
        if arg == ABSENT {
            return Some(Self::NOTHING);
        }
        let (device, inode) = arg.split_once(ID_SEPARATOR)?;
        Some(Self {
            id: Some((device.parse().ok()?, inode.parse().ok()?)),
            _open: None,
        })
    }
}

/// The open file, where the sandbox needs it, and what it is.
type Opened = (Option<File>, std::fs::Metadata);

/// Opens an absolute path one name at a time. `None` when a link is in it.
#[cfg(target_os = "linux")]
fn open_without_links(real: &Path) -> std::io::Result<Option<Opened>> {
    use rustix::fs::{CWD, Mode, OFlags, openat};
    use rustix::io::Errno;

    let flags = OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut names = real.components().peekable();
    if names.next() != Some(Component::RootDir) {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let mut at = openat(CWD, "/", flags | OFlags::DIRECTORY, Mode::empty())?;
    while let Some(name) = names.next() {
        let Component::Normal(name) = name else {
            return Err(std::io::ErrorKind::InvalidInput.into());
        };
        // Without `DIRECTORY`, the last name can be a file, or the link itself.
        let kind = if names.peek().is_some() {
            OFlags::DIRECTORY
        } else {
            OFlags::empty()
        };
        at = match openat(&at, name, flags | kind, Mode::empty()) {
            Ok(next) => next,
            Err(Errno::NOTDIR | Errno::LOOP) => return Ok(None),
            Err(err) => return Err(err.into()),
        };
    }
    let file = File::from(at);
    let meta = file.metadata()?;
    Ok((!meta.is_symlink()).then_some((Some(file), meta)))
}

/// Systems without the plugin sandbox: nothing runs with this policy.
#[cfg(not(target_os = "linux"))]
fn open_without_links(real: &Path) -> std::io::Result<Option<Opened>> {
    let meta = std::fs::symlink_metadata(real)?;
    if meta.is_symlink() || std::fs::canonicalize(real)? != real {
        return Ok(None);
    }
    Ok(Some((None, meta)))
}

#[cfg(unix)]
fn file_id(meta: &std::fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (meta.dev(), meta.ino())
}

#[cfg(not(unix))]
fn file_id(_meta: &std::fs::Metadata) -> (u64, u64) {
    (0, 0)
}

fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// The project's folder, resolved once, when Ruvi opened it. A plugin that is
/// started again later gets this folder or doesn't start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectRoot {
    path: PathBuf,
    real: PathBuf,
}

impl ProjectRoot {
    /// The project at `path`, which may go through links.
    #[must_use]
    pub fn new(path: &Path) -> Self {
        // A plugin starts in its own folder, where a relative path would name
        // something else.
        let path = if path.has_root() {
            path.to_path_buf()
        } else {
            std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
        };
        let goes_up = path.components().any(|part| part == Component::ParentDir);
        let path = if goes_up { real(&path) } else { path };
        Self {
            real: real(&path),
            path,
        }
    }

    /// The path as the user opened it, made absolute.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether the way to the project goes through `folder` and leaves it
    /// again: a link in there, not the user, chose the project.
    #[must_use]
    pub fn leaves(&self, folder: &Path) -> bool {
        let folder = real(folder);
        !self.real.starts_with(&folder)
            && self
                .path
                .ancestors()
                .any(|part| real(part).starts_with(&folder))
    }

    /// Checks that the folder is still the same one.
    ///
    /// # Errors
    /// [`Refused::Link`] when a link is in its way now.
    pub fn check(&self) -> Result<(), Refused> {
        Place::open(&self.real, true).map(drop)
    }
}

/// Finds the [`Place`] behind the paths of one policy.
pub(super) struct Places {
    /// Paths that may go through links of the user, and their real folders.
    known: Vec<(PathBuf, PathBuf)>,
}

impl Places {
    pub fn new(root: Option<&ProjectRoot>, data_dir: &Path) -> Self {
        let mut known = vec![(data_dir.to_path_buf(), real(data_dir))];
        known.extend(root.map(|root| (root.path.clone(), root.real.clone())));
        // The longest first: the project can be in the data directory.
        known.sort_by_key(|(path, _)| std::cmp::Reverse(path.components().count()));
        Self { known }
    }

    /// Opens the place `path` stands for. No link is followed below the
    /// known folders.
    pub fn open(&self, path: &Path, folder: bool) -> Result<Place, Refused> {
        let real = self.known.iter().find_map(|(known, real)| {
            let below = path.strip_prefix(known).ok()?;
            // Joining nothing would add a `/`, which follows a link.
            Some(if below.as_os_str().is_empty() {
                real.clone()
            } else {
                real.join(below)
            })
        });
        Place::open(real.as_deref().unwrap_or(path), folder)
    }
}

/// Ruvi's own files that no plugin may change: they decide what plugins may
/// do, or run outside the sandbox. Their links are resolved once, here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OwnFiles(Vec<OwnFile>);

#[derive(Clone, Debug, PartialEq, Eq)]
struct OwnFile {
    /// What the user calls it.
    name: &'static str,
    /// It, its folder and what both link to. Changing a folder that holds one
    /// of these can replace it.
    found: Vec<PathBuf>,
    /// Its real path, when nothing in it may change either.
    folder: Option<PathBuf>,
}

impl OwnFiles {
    /// Protects `path` from plugins that may change a folder that holds it.
    /// `name` is what the user calls it.
    pub fn add_file(&mut self, path: &Path, name: &'static str) {
        self.add(path, name, false);
    }

    /// Protects `path` and everything in it.
    pub fn add_folder(&mut self, path: &Path, name: &'static str) {
        self.add(path, name, true);
    }

    fn add(&mut self, path: &Path, name: &'static str, folder: bool) {
        let parent = path.parent().unwrap_or(path);
        let real_parent = real(parent);
        // It can be missing now and made later, in the real folder.
        let real_path = path.canonicalize().unwrap_or_else(|_| {
            path.file_name()
                .map_or_else(|| real_parent.clone(), |file| real_parent.join(file))
        });
        self.0.push(OwnFile {
            name,
            folder: folder.then(|| real_path.clone()),
            found: vec![
                path.to_path_buf(),
                real_path,
                parent.to_path_buf(),
                real_parent,
            ],
        });
    }

    /// Checks that a plugin may change `place`.
    ///
    /// # Errors
    /// [`Refused::Own`] when it reaches one of these files.
    pub fn check(&self, place: &Path) -> Result<(), Refused> {
        let real_place = real(place);
        let reached = self.0.iter().find(|own| {
            let held = |file: &PathBuf| file.starts_with(place) || file.starts_with(&real_place);
            let inside = |folder: &PathBuf| real_place.starts_with(folder);
            own.found.iter().any(held) || own.folder.as_ref().is_some_and(inside)
        });
        reached.map_or(Ok(()), |own| {
            Err(Refused::Own {
                place: place.to_path_buf(),
                name: own.name,
            })
        })
    }
}

#[cfg(all(test, unix))]
#[path = "../sandbox_places_tests.rs"]
mod tests;
