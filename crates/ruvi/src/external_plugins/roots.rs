//! The folders a plugin reaches through Ruvi (`editor/open`, `tab/open`,
//! `review/propose`): each is resolved once, when the plugin gets it, and
//! never again. A link put in its place later leads out of it (decision
//! 0070).

use std::path::{Path, PathBuf};

use ruvi_core::sandbox::{ProjectRoot, real_path};
use ruvi_core::tab_context::is_inside;

/// A folder a plugin may reach.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Root {
    /// As the user and the plugin name it, maybe through links.
    named: PathBuf,
    /// Without links. Empty for no folder at all.
    real: PathBuf,
}

impl Root {
    /// The folder `named` leads to now.
    pub(crate) fn resolve(named: &Path) -> Self {
        Self {
            named: named.to_path_buf(),
            real: real_path(named),
        }
    }

    /// The folder at `real`, a path that is already resolved.
    pub(crate) fn at_real(real: PathBuf) -> Self {
        Self {
            named: PathBuf::new(),
            real,
        }
    }

    pub(crate) fn real(&self) -> &Path {
        &self.real
    }

    /// Whether the resolved path `real` is in this folder.
    pub(crate) fn holds(&self, real: &Path) -> bool {
        is_inside(real, &self.real)
    }

    /// What follows this folder in `path`, by either of its names.
    pub(crate) fn strip<'p>(&self, path: &'p Path) -> Option<&'p Path> {
        let mut names = [&self.real, &self.named].into_iter();
        let below = names.find_map(|name| is_inside(path, name).then(|| path.strip_prefix(name)));
        below?.ok()
    }
}

impl From<&ProjectRoot> for Root {
    fn from(project: &ProjectRoot) -> Self {
        Self {
            named: project.path().to_path_buf(),
            real: project.real().to_path_buf(),
        }
    }
}
