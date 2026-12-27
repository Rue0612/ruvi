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

    pub(super) const fn existed(&self) -> bool {
        self.id.is_some()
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

/// Where a path leads, and through which links.
struct Way {
    real: PathBuf,
    /// The real path of each link itself, not of what it points to.
    links: Vec<PathBuf>,
}

/// Follows the links of an absolute path one name at a time. What doesn't
/// exist is kept as written.
#[cfg(unix)]
fn follow(path: &Path) -> Way {
    /// As many as Linux follows. The next one stays in the path, and opening
    /// that is refused.
    const MAX_LINKS: usize = 40;
    /// More names than a usual path has. Links can make endless ones.
    const MAX_NAMES: usize = 256;
    let mut way = Way {
        real: PathBuf::new(),
        links: Vec::new(),
    };
    let names = |path: &Path| -> Vec<PathBuf> {
        let names = path.components().rev();
        names.map(|name| PathBuf::from(name.as_os_str())).collect()
    };
    let mut left = names(path);
    while let Some(name) = left.pop() {
        match name.components().next() {
            Some(Component::ParentDir) => {
                way.real.pop();
            }
            Some(Component::Normal(_)) => {
                let next = way.real.join(name);
                let target = std::fs::read_link(&next).map(|target| names(&target));
                match target {
                    Ok(target)
                        if way.links.len() < MAX_LINKS && left.len() + target.len() < MAX_NAMES =>
                    {
                        way.links.push(next);
                        left.extend(target);
                    }
                    _ => way.real = next,
                }
            }
            Some(root @ Component::RootDir) => way.real = PathBuf::from(root.as_os_str()),
            _ => {}
        }
    }
    // The disk can ignore case: this gives the names as they are on it.
    #[cfg(target_os = "macos")]
    if let Ok(real) = way.real.canonicalize() {
        way.real = real;
    }
    way
}

/// Systems without the plugin sandbox need only the real path.
#[cfg(not(unix))]
fn follow(path: &Path) -> Way {
    let lexical = || {
        let mut real = PathBuf::new();
        for name in path.components() {
            match name {
                Component::CurDir => {}
                Component::ParentDir => {
                    real.pop();
                }
                name => real.push(name),
            }
        }
        real
    };
    Way {
        real: path.canonicalize().unwrap_or_else(|_| lexical()),
        links: Vec::new(),
    }
}

/// The project's folder, resolved once, when Ruvi opened it. A plugin that is
/// started again later gets the folder at this same real path or doesn't start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectRoot {
    path: PathBuf,
    real: PathBuf,
    /// The links that led to it.
    links: Vec<PathBuf>,
    by_plugin: bool,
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
        let Way { real, links } = follow(&path);
        let goes_up = path.components().any(|part| part == Component::ParentDir);
        Self {
            path: if goes_up { real.clone() } else { path },
            real,
            links,
            by_plugin: false,
        }
    }

    /// Adds the links the user went through to `shell_dir`, the working
    /// directory as the shell names it: the system only knows its real path.
    /// They count when the project was `named` from there, also with `..`, and
    /// when one of the two folders holds the other: programs that the user
    /// runs there can pass on the real path.
    #[must_use]
    pub fn opened_from(mut self, shell_dir: &Path, named: bool) -> Self {
        if shell_dir.is_absolute() {
            let way = follow(shell_dir);
            if named || self.real.starts_with(&way.real) || way.real.starts_with(&self.real) {
                self.links.extend(way.links);
            }
        }
        self
    }

    /// Notes whether a link in one of `folders`, each the data of a plugin,
    /// leads to this project outside it.
    #[must_use]
    pub fn checked_against(mut self, folders: &[PathBuf]) -> Self {
        self.by_plugin = folders.iter().any(|folder| {
            let folder = follow(folder).real;
            !self.real.starts_with(&folder) && self.links.iter().any(|l| l.starts_with(&folder))
        });
        self
    }

    /// Whether a plugin's link, not the user, chose the project
    /// ([`Self::checked_against`]).
    #[must_use]
    pub const fn chosen_by_plugin(&self) -> bool {
        self.by_plugin
    }

    /// The project's real folder, without links.
    #[must_use]
    pub fn real(&self) -> &Path {
        &self.real
    }

    /// The path as the user opened it, made absolute.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The links on the way to it, each by its own real path.
    pub(crate) fn links(&self) -> &[PathBuf] {
        &self.links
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
    pub fn new(root: Option<&ProjectRoot>, folders: &[&Path]) -> Self {
        let folders = folders.iter();
        let mut known: Vec<_> = folders
            .map(|path| (path.to_path_buf(), follow(path).real))
            .collect();
        known.extend(root.map(|root| (root.path.clone(), root.real.clone())));
        // The longest first: the project can be in the data directory.
        known.sort_by_key(|(path, _)| std::cmp::Reverse(path.components().count()));
        Self { known }
    }

    /// The real path `path` stands for. No link is followed below the known
    /// folders: opening the result finds them.
    pub fn real(&self, path: &Path) -> PathBuf {
        let real = self.known.iter().find_map(|(known, real)| {
            let below = path.strip_prefix(known).ok()?;
            // Joining nothing would add a `/`, which follows a link.
            Some(if below.as_os_str().is_empty() {
                real.clone()
            } else {
                real.join(below)
            })
        });
        real.unwrap_or_else(|| path.to_path_buf())
    }

    /// A folder that a plugin may change.
    pub fn writable(&self, path: &Path) -> Result<Place, Refused> {
        Place::open(&self.real(path), true)
    }

    /// A file or folder that a plugin may only read. It isn't kept open,
    /// because a repository can have thousands of worktrees.
    pub fn read_only(&self, path: &Path) -> Result<Place, Refused> {
        let place = Place::open(&self.real(path), false)?;
        Ok(Place {
            id: place.id,
            _open: None,
        })
    }

    /// A folder of programs from `$PATH`, or `None` when it can't be opened or
    /// a link in a folder that plugins may change leads there. A folder that
    /// holds `home` isn't one of programs.
    pub fn programs(
        &self,
        path: &Path,
        home: Option<&Path>,
        own_files: &OwnFiles,
    ) -> Option<Place> {
        let way = follow(path);
        let plugin_made = |link: &PathBuf| {
            let known = self.known.iter().map(|(_, real)| real);
            known
                .chain(&own_files.changeable)
                .any(|dir| link.starts_with(dir))
        };
        let holds_home = home.is_some_and(|home| follow(home).real.starts_with(&way.real));
        if holds_home || way.links.iter().any(plugin_made) {
            return None;
        }
        Place::open(&way.real, true).ok()
    }
}

/// Ruvi's own files that no plugin may change: they decide what plugins may
/// do, or run outside the sandbox. Their links are resolved once, here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OwnFiles {
    files: Vec<OwnFile>,
    /// Real folders that some plugin may change.
    changeable: Vec<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct OwnFile {
    /// What the user calls it.
    name: &'static str,
    /// It, its folder, what both lead to and every link on the way. Changing a
    /// folder that holds one of these can replace it.
    found: Vec<PathBuf>,
    /// Its real path, when nothing in it may change either.
    folder: Option<PathBuf>,
}

impl OwnFile {
    fn new(path: &Path, name: &'static str) -> Self {
        // It can be missing now and made later: then this is where.
        let Way { real, links } = follow(path);
        let mut found = vec![path.to_path_buf(), real];
        found.extend(links);
        let parents = found.iter().filter_map(|path| path.parent());
        let parents: Vec<_> = parents.map(Path::to_path_buf).collect();
        found.extend(parents);
        Self {
            name,
            found,
            folder: None,
        }
    }
}

impl OwnFiles {
    /// Protects `path` from plugins that may change a folder that holds it.
    /// `name` is what the user calls it.
    pub fn add_file(&mut self, path: &Path, name: &'static str) {
        self.files.push(OwnFile::new(path, name));
    }

    /// Protects `path` and everything in it, except what
    /// [`Self::add_changeable`] adds.
    pub fn add_folder(&mut self, path: &Path, name: &'static str) {
        self.files.push(OwnFile {
            folder: Some(follow(path).real),
            ..OwnFile::new(path, name)
        });
    }

    /// Plugins may change `folder`. Links in it can be their work, so none may
    /// choose what another path means.
    pub fn add_changeable(&mut self, folder: &Path) {
        self.changeable.push(follow(folder).real);
    }

    /// Checks that a plugin may change `place`, whose real path is `real`.
    ///
    /// # Errors
    /// [`Refused::Own`] when it reaches one of these files.
    pub fn check(&self, place: &Path, real: &Path) -> Result<(), Refused> {
        let reached = self.files.iter().find(|own| {
            let held = |file: &PathBuf| file.starts_with(place) || file.starts_with(real);
            let inside = |folder: &PathBuf| {
                // One that holds the folder itself is no exception in it.
                let within = |dir: &PathBuf| real.starts_with(dir) && !folder.starts_with(dir);
                real.starts_with(folder) && !self.changeable.iter().any(within)
            };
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
