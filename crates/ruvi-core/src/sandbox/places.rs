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

use crate::no_links;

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
        match no_links::find(real) {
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
    /// The path from its first [`is_process_link`] on, not followed.
    process: Option<PathBuf>,
    /// Whether the last name of the path was itself a link.
    last: bool,
}

/// Whether `path`, below `/proc`, is a link that the system doesn't follow by
/// its text: it leads to what a process has open, and the text can name
/// another file here. The folders of Ruvi's own process are what they say.
fn is_process_link(path: &Path) -> bool {
    let Ok(below) = path.strip_prefix("/proc") else {
        return false;
    };
    let folder = below.parent().unwrap_or(below);
    let own = || folder == Path::new(&std::process::id().to_string());
    let name = below.file_name().and_then(|name| name.to_str());
    folder.ends_with("fd") || (matches!(name, Some("root" | "cwd" | "exe")) && !own())
}

/// Whether a path from [`real_path`] goes through what a process has open, so
/// that only the system can follow it.
#[must_use]
pub fn through_process(real: &Path) -> bool {
    real.ancestors().any(is_process_link)
}

/// Follows the links of an absolute path one name at a time. What doesn't
/// exist is kept as written.
#[cfg(unix)]
fn follow(path: &Path) -> Way {
    /// As many as Linux follows. The next one stays in the path, and opening
    /// that is refused.
    const MAX_LINKS: usize = 40;
    let mut way = Way {
        real: PathBuf::new(),
        links: Vec::new(),
        process: None,
        last: false,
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
                match std::fs::read_link(&next) {
                    Ok(target) if way.links.len() < MAX_LINKS => {
                        if way.process.is_none() && is_process_link(&next) {
                            let rest = left.iter().rev();
                            way.process = Some(rest.fold(next.clone(), |at, name| at.join(name)));
                        }
                        way.last |= left.is_empty();
                        way.links.push(next);
                        left.extend(names(&target));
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
    let mut real = PathBuf::new();
    for name in path.components() {
        match name {
            Component::CurDir => {}
            Component::ParentDir => {
                real.pop();
            }
            Component::Normal(name) => {
                real.push(name);
                real = real.canonicalize().unwrap_or(real);
            }
            // A drive alone is not a folder: `S:` is where the user is in it.
            root => real.push(root),
        }
    }
    Way {
        real,
        links: Vec::new(),
        process: None,
        last: path.is_symlink(),
    }
}

/// The real path of `path`, without links. What doesn't exist is kept as
/// written, also behind a link that leads there. So is what comes after a
/// link to what a process has open ([`through_process`]).
#[must_use]
pub fn real_path(path: &Path) -> PathBuf {
    real_path_and_link(path).0
}

/// [`real_path`], and whether the last name of `path` was a link when it was
/// followed.
pub(crate) fn real_path_and_link(path: &Path) -> (PathBuf, bool) {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let way = follow(&path);
    let real = way.process.unwrap_or_else(|| on_disk(way.real));
    (real, way.last)
}

/// `real` with its names as the disk has them: macOS finds a file by its name
/// in any case.
fn on_disk(real: PathBuf) -> PathBuf {
    if cfg!(target_os = "macos") {
        crate::watcher::normalize_watch_path(&real)
    } else {
        real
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
        let Way { real, links, .. } = follow(&path);
        let real = on_disk(real);
        let goes_up = path.components().any(|part| part == Component::ParentDir);
        Self {
            path: if goes_up { real.clone() } else { path },
            real,
            links,
        }
    }

    /// Adds the links the user went through to `shell_dir`, the working
    /// directory as the shell names it: the system only knows its real path.
    #[must_use]
    pub fn opened_from(mut self, shell_dir: &Path) -> Self {
        if shell_dir.is_absolute() {
            let way = follow(shell_dir);
            // The project can also start above the shell's directory.
            if self.real.starts_with(&way.real) || way.real.starts_with(&self.real) {
                self.links.extend(way.links);
            }
        }
        self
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

    /// Whether a link is in the way to it.
    pub(crate) const fn through_link(&self) -> bool {
        !self.links.is_empty()
    }

    /// Whether a link in `folder` leads to this project outside it: the link,
    /// not the user, chose the project.
    #[must_use]
    pub fn leaves(&self, folder: &Path) -> bool {
        let folder = follow(folder).real;
        !self.real.starts_with(&folder) && self.links.iter().any(|l| l.starts_with(&folder))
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

    /// Links in `folder` can be a plugin's work, so none may choose what
    /// another path means.
    pub fn add_changeable(&mut self, folder: &Path) {
        self.changeable.push(follow(folder).real);
    }

    fn add(&mut self, path: &Path, name: &'static str, folder: bool) {
        // It can be missing now and made later: then this is where.
        let Way { real, links, .. } = follow(path);
        let mut found = vec![path.to_path_buf(), real.clone()];
        found.extend(links);
        let parents = found.iter().filter_map(|path| path.parent());
        let parents: Vec<_> = parents.map(Path::to_path_buf).collect();
        found.extend(parents);
        self.files.push(OwnFile {
            name,
            found,
            folder: folder.then_some(real),
        });
    }

    /// Checks that a plugin may change `place`, whose real path is `real`.
    ///
    /// # Errors
    /// [`Refused::Own`] when it reaches one of these files.
    pub fn check(&self, place: &Path, real: &Path) -> Result<(), Refused> {
        let reached = self.files.iter().find(|own| {
            let held = |file: &PathBuf| file.starts_with(place) || file.starts_with(real);
            let inside = |folder: &PathBuf| real.starts_with(folder);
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
