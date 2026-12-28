//! Where a path leads: its links followed one name at a time.

use std::path::{Component, Path, PathBuf};

/// Where a path leads, and through which links.
pub(super) struct Way {
    pub(super) real: PathBuf,
    /// The real path of each link itself, not of what it points to.
    pub(super) links: Vec<PathBuf>,
    /// The real path of each name that was looked up, links included.
    pub(super) steps: Vec<PathBuf>,
    /// Whether every link was followed. If not, `real` ends with the first one
    /// that wasn't, so that opening it is refused.
    pub(super) ends: bool,
    /// The path from its first [`is_process_link`] on, not followed.
    process: Option<PathBuf>,
    /// Whether the last name of the path was itself a link.
    last: bool,
    /// Whether a link on the way leads to nothing.
    nowhere: bool,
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
pub(crate) fn through_process(real: &Path) -> bool {
    real.ancestors().any(is_process_link)
}

/// Follows the links of an absolute path. What doesn't exist is kept as
/// written.
pub(super) fn follow(path: &Path) -> Way {
    follow_from(path, &|_| true)
}

/// [`follow`], one name at a time. It stops at a `..` in a folder that isn't
/// `inside`.
#[cfg(unix)]
fn follow_from(path: &Path, inside: &dyn Fn(&Path) -> bool) -> Way {
    /// As many as Linux follows.
    const MAX_LINKS: usize = 40;
    /// More names than a usual path has. Links can make endless ones.
    const MAX_NAMES: usize = 256;
    let mut way = Way {
        real: PathBuf::new(),
        links: Vec::new(),
        steps: Vec::new(),
        ends: true,
        process: None,
        last: false,
        nowhere: false,
    };
    // How many names were left when the names of a link's target came.
    let mut after_link: Option<usize> = None;
    let names = |path: &Path| -> Vec<PathBuf> {
        let names = path.components().rev();
        names.map(|name| PathBuf::from(name.as_os_str())).collect()
    };
    let mut left = names(path);
    while let Some(name) = left.pop() {
        after_link = after_link.filter(|&after| left.len() >= after);
        match name.components().next() {
            Some(Component::ParentDir) => {
                if !inside(&way.real) {
                    way.ends = false;
                    return way;
                }
                way.real.pop();
            }
            Some(Component::Normal(_)) => {
                let next = way.real.join(name);
                way.steps.push(next.clone());
                let target = match std::fs::read_link(&next) {
                    Ok(target) => target,
                    Err(err) => {
                        // What exists and is no link is `InvalidInput`.
                        let missing = err.kind() != std::io::ErrorKind::InvalidInput;
                        way.nowhere |= missing && after_link.is_some();
                        way.real = next;
                        continue;
                    }
                };
                if way.process.is_none() && is_process_link(&next) {
                    let rest = left.iter().rev();
                    way.process = Some(rest.fold(next.clone(), |at, name| at.join(name)));
                }
                way.last |= left.is_empty();
                way.links.push(next.clone());
                let target = names(&target);
                if way.links.len() > MAX_LINKS || left.len() + target.len() >= MAX_NAMES {
                    way.real = next;
                    way.ends = false;
                    return way;
                }
                after_link.get_or_insert(left.len());
                left.extend(target);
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
fn follow_from(path: &Path, inside: &dyn Fn(&Path) -> bool) -> Way {
    let mut real = PathBuf::new();
    let mut ends = true;
    let mut nowhere = false;
    for name in path.components() {
        match name {
            Component::CurDir => {}
            Component::ParentDir => {
                ends &= inside(&real);
                real.pop();
            }
            Component::Normal(name) => {
                real.push(name);
                match real.canonicalize() {
                    Ok(found) => real = found,
                    Err(_) => nowhere |= real.is_symlink(),
                }
            }
            // A drive alone is not a folder: `S:` is where the user is in it.
            root => real.push(root),
        }
    }
    Way {
        real,
        links: Vec::new(),
        steps: Vec::new(),
        ends,
        process: None,
        last: path.is_symlink(),
        nowhere,
    }
}

/// The real path of `path`, without links. What doesn't exist is kept as
/// written, also behind a link that leads there. So is what comes after a
/// link to what a process has open, which only the system can follow.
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

/// Where a path leads, all from one look at it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Led {
    /// The path without links.
    pub real: PathBuf,
    /// Whether a link on the way leads to nothing, so that saving there makes
    /// what it names.
    pub nowhere: bool,
}

/// Where an absolute `path` that a plugin gave leads, when it may reach what
/// is `inside`. `None` when its links don't end, when it goes
/// through what a process has open, and when a `..` is in a folder that isn't
/// `inside`: where that leads tells what the folder really is.
#[must_use]
pub fn lead_plugin(path: &Path, inside: &dyn Fn(&Path) -> bool) -> Option<Led> {
    let way = follow_from(path, inside);
    (way.ends && way.process.is_none()).then(|| Led {
        real: on_disk(way.real),
        nowhere: way.nowhere,
    })
}

/// What is at `real`, a path without links. Nothing is found behind a link.
///
/// # Errors
/// As [`std::fs::symlink_metadata`].
pub fn metadata_without_links(real: &Path) -> std::io::Result<std::fs::Metadata> {
    let found = crate::no_links::find(real)?;
    found.map_or_else(
        || Err(std::io::ErrorKind::NotFound.into()),
        |(_, meta)| Ok(meta),
    )
}

/// Opens the plain file at `real`, a path without links. Nothing is opened
/// behind a link.
///
/// # Errors
/// What the system says, or [`std::io::ErrorKind::InvalidInput`] for anything
/// other than a plain file.
pub fn open_without_links(real: &Path) -> std::io::Result<std::fs::File> {
    let not_plain = || std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a plain file");
    let file = crate::no_links::open_file(real)?.ok_or_else(not_plain)?;
    if file.metadata()?.is_file() {
        Ok(file)
    } else {
        Err(not_plain())
    }
}

/// `real` with its names as the disk has them: macOS finds a file by its name
/// in any case.
pub(super) fn on_disk(real: PathBuf) -> PathBuf {
    if cfg!(target_os = "macos") {
        crate::watcher::normalize_watch_path(&real)
    } else {
        real
    }
}
