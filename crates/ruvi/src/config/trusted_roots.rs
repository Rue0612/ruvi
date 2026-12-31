//! `trusted_roots.toml`: the workspace folders the user trusts.

use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use ruvi_core::persistence::write_private_atomic;
use ruvi_core::project::{holds_home, repository_root};
use serde::{Deserialize, Serialize};

use super::{ConfigError, XdgPaths};

/// Persisted list of workspace directories trusted by the user (`trusted_roots.toml`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrustedRoots {
    /// Canonicalized or normalized directory roots marked as trusted.
    pub roots: BTreeSet<PathBuf>,
    /// Projects whose language servers may answer in library files.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub libraries: BTreeSet<PathBuf>,
    /// Projects where the user answered no to that.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub no_libraries: BTreeSet<PathBuf>,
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
        write_private_atomic(path, serialized.as_bytes())?;
        Ok(())
    }

    /// Marks `root` as trusted (canonicalizing when the path exists).
    pub fn trust(&mut self, root: &Path) {
        // An answer from before the trust was taken away doesn't come back.
        self.forget_untrusted();
        self.roots.insert(normalize_trust_path(root));
    }

    /// Keeps whether the language servers of the project at `root` may answer
    /// in library files.
    pub fn set_libraries(&mut self, root: &Path, allowed: bool) {
        self.forget_untrusted();
        let root = normalize_trust_path(root);
        let (list, other) = if allowed {
            (&mut self.libraries, &mut self.no_libraries)
        } else {
            (&mut self.no_libraries, &mut self.libraries)
        };
        other.remove(&root);
        list.insert(root);
    }

    /// The answer for the project at `root`: `None` until the user gives one,
    /// and while the project isn't trusted.
    #[must_use]
    pub fn reads_libraries(&self, root: &Path) -> Option<bool> {
        let root = normalize_trust_path(root);
        let answer = if self.no_libraries.contains(&root) {
            false
        } else if self.libraries.contains(&root) {
            true
        } else {
            return None;
        };
        self.is_trusted(&root).then_some(answer)
    }

    /// Whether `file` is in a trusted folder, and not in another repository
    /// inside it.
    #[must_use]
    pub fn holds_file(&self, file: &Path) -> bool {
        let file = normalize_trust_path(file);
        let repository = repository_root(&file);
        let home = etcetera::home_dir().ok();
        self.roots.iter().any(|root| {
            file.starts_with(root)
                && repository_root(root) == repository
                && !home.as_deref().is_some_and(|home| holds_home(root, home))
        })
    }

    /// Drops the answers of projects that aren't trusted anymore.
    fn forget_untrusted(&mut self) {
        let mut answers = std::mem::take(&mut self.libraries);
        answers.retain(|root| self.is_trusted(root));
        self.libraries = answers;
        let mut answers = std::mem::take(&mut self.no_libraries);
        answers.retain(|root| self.is_trusted(root));
        self.no_libraries = answers;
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

pub(super) fn normalize_trust_path(path: &Path) -> PathBuf {
    if let Ok(canon) = fs::canonicalize(path) {
        return canon;
    }
    ruvi_core::path_util::lexical_normalize(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_about_libraries_goes_away_with_the_trust() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        fs::create_dir(&project).unwrap();
        let file = dir.path().join("trusted_roots.toml");
        let mut roots = TrustedRoots::default();
        roots.trust(&project);
        assert_eq!(roots.reads_libraries(&project), None);
        roots.set_libraries(&project, true);
        assert_eq!(roots.reads_libraries(&project), Some(true));
        roots.set_libraries(&project, false);
        assert_eq!(roots.reads_libraries(&project), Some(false));
        assert!(roots.libraries.is_empty());
        roots.save_to_path(&file).unwrap();
        assert_eq!(TrustedRoots::load_from_path(&file).unwrap(), roots);

        roots.set_libraries(&project, true);
        roots.roots.clear();
        assert_eq!(roots.reads_libraries(&project), None);
        roots.trust(&project);
        assert_eq!(roots.reads_libraries(&project), None, "it came back");
    }

    #[test]
    fn a_trusted_folder_holds_its_files_but_no_other_repository() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        let clone = project.join("clone");
        fs::create_dir_all(clone.join(".git")).unwrap();
        let mut roots = TrustedRoots::default();
        roots.trust(&project);
        // Without Git, and then with it.
        for _ in 0..2 {
            assert!(roots.holds_file(&project.join("src/main.rs")));
            assert!(!roots.holds_file(&clone.join("main.rs")));
            assert!(!roots.holds_file(&dir.path().join("library/lib.rs")));
            fs::create_dir_all(project.join(".git")).unwrap();
        }
    }

    /// Why: the list may be a link into the user's dotfiles, which a save
    /// must not turn into a plain file.
    #[cfg(unix)]
    #[test]
    fn a_save_writes_through_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let dotfiles = dir.path().join("dotfiles");
        fs::create_dir(&dotfiles).unwrap();
        fs::create_dir(dir.path().join("config")).unwrap();
        let file = dir.path().join("config/trusted_roots.toml");
        // Relative, and with nothing there yet the first time.
        std::os::unix::fs::symlink("../dotfiles/trusted.toml", &file).unwrap();
        let mut roots = TrustedRoots::default();
        for project in ["one", "two"] {
            roots.trust(&dir.path().join(project));
            roots.save_to_path(&file).unwrap();
            assert!(file.is_symlink(), "the link became a file");
            let real = dotfiles.join("trusted.toml");
            assert_eq!(TrustedRoots::load_from_path(&real).unwrap(), roots);
        }
    }

    /// Why: a link may lead to what isn't the user's file.
    #[cfg(unix)]
    #[test]
    fn a_save_refuses_a_link_to_what_is_not_a_file_of_the_user() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("trusted_roots.toml");
        for target in ["/dev/null", "/proc/version", "trusted_roots.toml"] {
            std::os::unix::fs::symlink(target, &file).unwrap();
            assert!(
                TrustedRoots::default().save_to_path(&file).is_err(),
                "{target}"
            );
            assert_eq!(fs::read_link(&file).unwrap(), Path::new(target));
            fs::remove_file(&file).unwrap();
        }
    }
}
