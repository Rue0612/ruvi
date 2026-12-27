//! The folders a plugin reaches through Ruvi (`editor/open`, `tab/open`,
//! `review/propose`): each is resolved once, when the plugin gets it, and
//! never again. A link put in its place later leads out of it (decision
//! 0070).

use std::path::{Path, PathBuf};

use ruvi_core::sandbox::{Led, ProjectRoot, lead_plugin, real_path};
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

/// `path`, starting at the real path of the one of `roots` that it names.
pub(crate) fn from_real<'r>(path: &Path, roots: impl IntoIterator<Item = &'r Root>) -> PathBuf {
    let below = |root: &Root| {
        // The name can lead elsewhere by now: then it isn't this folder's.
        let named = is_inside(path, &root.real) || real_path(&root.named) == root.real;
        let below = root.strip(path).filter(|_| named)?;
        Some(root.real.join(below))
    };
    roots
        .into_iter()
        .find_map(below)
        .unwrap_or_else(|| path.to_path_buf())
}

/// Where `path`, given by a plugin that may reach `roots`, leads. It can be outside `roots`; the plugin is told no more than that.
/// `None` is outside too.
pub(crate) fn lead(path: &Path, roots: &[Root]) -> Option<Led> {
    let inside = |real: &Path| roots.iter().any(|root| root.holds(real));
    lead_plugin(&from_real(path, roots), &inside)
}

impl From<&ProjectRoot> for Root {
    fn from(project: &ProjectRoot) -> Self {
        Self {
            named: project.path().to_path_buf(),
            real: project.real().to_path_buf(),
        }
    }
}
