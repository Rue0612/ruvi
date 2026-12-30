//! `trusted_roots.toml`: the workspace folders the user trusts.

use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use ruvi_core::persistence::write_secure_atomic;
use ruvi_core::project::{holds_home, repository_root};
use serde::{Deserialize, Serialize};

use super::{ConfigError, XdgPaths};

/// Persisted list of workspace directories trusted by the user (`trusted_roots.toml`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrustedRoots {
    /// Canonicalized or normalized directory roots marked as trusted.
    pub roots: BTreeSet<PathBuf>,
}

impl TrustedRoots {
    /// Loads `trusted_roots.toml` from `path`, returning an empty set if missing.
    pub fn load_from_path(path: &Path) -> Result<Self, ConfigError> {
        match fs::read_to_string(path) {
            Ok(raw) => Ok(toml::from_str(&raw)?),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(ConfigError::Io(err)),
        }
    }

    /// Loads `trusted_roots.toml` using [`XdgPaths::trusted_roots_file`], logging and
    /// falling back to empty on parse/read errors.
    #[must_use]
    pub fn load_or_default(paths: &XdgPaths) -> Self {
        let path = paths.trusted_roots_file();
        match Self::load_from_path(&path) {
            Ok(roots) => roots,
            Err(err) => {
                log::warn!("failed to load {}: {err}", path.display());
                Self::default()
            }
        }
    }

    /// Saves `self` atomically/securely to `path` with `0o700` parent dir and `0o600` file mode.
    pub fn save_to_path(&self, path: &Path) -> Result<(), ConfigError> {
        let serialized = toml::to_string_pretty(self)?;
        write_secure_atomic(path, serialized.as_bytes())?;
        Ok(())
    }

    /// Marks `root` as trusted (canonicalizing when the path exists).
    pub fn trust(&mut self, root: &Path) {
        self.roots.insert(normalize_trust_path(root));
    }

    /// Returns `true` if `candidate` is a trusted root, or lies beneath one
    /// in the same git repository. Another repository inside it, or a folder
    /// beneath a root outside git, came from somewhere else and needs its own
    /// answer. The home directory (or one above it) covers only itself, even
    /// with a `.git` of dotfiles.
    #[must_use]
    pub fn is_trusted(&self, candidate: &Path) -> bool {
        self.is_trusted_with_home(candidate, etcetera::home_dir().ok().as_deref())
    }

    pub(super) fn is_trusted_with_home(&self, candidate: &Path, home: Option<&Path>) -> bool {
        let target = normalize_trust_path(candidate);
        let repository = repository_root(&target);
        let covers = |root: &Path| {
            repository.is_some()
                && target.starts_with(root)
                && repository_root(root) == repository
                && !home.is_some_and(|home| holds_home(root, home))
        };
        self.roots
            .iter()
            .any(|root| target == *root || covers(root))
    }
}

fn normalize_trust_path(path: &Path) -> PathBuf {
    if let Ok(canon) = fs::canonicalize(path) {
        return canon;
    }
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(comp.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}
