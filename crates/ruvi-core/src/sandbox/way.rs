//! Following a path's links by hand, to know each one.

use std::path::{Component, Path, PathBuf};

/// Where a path leads, and through which links.
pub(super) struct Way {
    pub real: PathBuf,
    /// The real path of each link itself, not of what it points to.
    pub links: Vec<PathBuf>,
    /// Whether every link was followed. If not, `real` ends with the first one
    /// that wasn't, so that opening it is refused.
    pub ends: bool,
}

/// Follows the links of an absolute path one name at a time. What doesn't
/// exist is kept as written.
#[cfg(unix)]
pub(super) fn follow(path: &Path) -> Way {
    /// As many as Linux follows.
    const MAX_LINKS: usize = 40;
    /// More names than a usual path has. Links can make endless ones.
    const MAX_NAMES: usize = 256;
    let mut way = Way {
        real: PathBuf::new(),
        links: Vec::new(),
        ends: true,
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
                let Ok(target) = std::fs::read_link(&next) else {
                    way.real = next;
                    continue;
                };
                way.links.push(next.clone());
                let target = names(&target);
                if way.links.len() > MAX_LINKS || left.len() + target.len() >= MAX_NAMES {
                    way.real = next;
                    way.ends = false;
                    return way;
                }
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
pub(super) fn follow(path: &Path) -> Way {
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
        ends: true,
    }
}
