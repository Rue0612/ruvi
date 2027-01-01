//! Grammar registry: every language is an installable grammar package,
//! loaded lazily the first time a file of that language is opened.
//!
//! # Grammar packages
//!
//! Any Tree-sitter grammar can be installed as a package directory under the
//! registry's packages directory (Ruvi uses `$XDG_DATA_HOME/ruvi/grammars/`):
//!
//! ```text
//! grammars/<name>/
//!   grammar.toml          # name, file_types, file_names, optional symbol
//!   src/parser.c          # generated parser (+ optional scanner.c, tree_sitter/*.h)
//!   queries/highlights.scm
//!   lib/                  # compiled parser cache, created on first load
//!                         # (catalog installs keep only this: no `src/`)
//! ```
//!
//! The parser is compiled once with the system C compiler and cached in
//! `lib/`, or comes already compiled (decision 0083). Later loads just open
//! that library, and only when a file of that language is opened. Removing the directory uninstalls the language;
//! listing it in `disabled` turns it off without removing it.

use super::highlights::{Highlights, additions_for};
use super::injections::{self, Injections};
use super::library;
use super::manifest::{GrammarManifest, read_manifest, valid_ident, validate_manifest};
use super::queries::Indents;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use tree_sitter::{Language, Query};

use crate::highlight::HighlightGroup;

/// Errors raised while finding, compiling or loading a grammar.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GrammarError {
    /// No installed grammar has this name.
    #[error("no tree-sitter grammar named `{0}` is installed")]
    NotFound(String),
    /// The grammar is listed in the `disabled` set.
    #[error("tree-sitter grammar `{0}` is disabled")]
    Disabled(String),
    /// The package's `grammar.toml` is missing or invalid.
    #[error("invalid grammar manifest {path}: {message}")]
    Manifest {
        /// Path of the manifest.
        path: PathBuf,
        /// What went wrong.
        message: String,
    },
    /// Compiling or opening the package's parser failed.
    #[error("failed to load tree-sitter grammar `{name}`: {message}")]
    Load {
        /// Grammar name.
        name: String,
        /// Loader error text.
        message: String,
    },
    /// A highlight query failed to compile.
    #[error("invalid tree-sitter query for `{name}`: {message}")]
    Query {
        /// Grammar name.
        name: String,
        /// Tree-sitter's error message.
        message: String,
    },
}

/// Names of languages that are neither a grammar's name nor an extension.
const OTHER_NAMES: [(&str, &str); 2] = [("golang", "go"), ("shell", "bash")];

/// A grammar together with its compiled queries.
#[derive(Debug)]
pub struct LanguageConfig {
    name: String,
    language: Language,
    pub(super) highlights: Highlights,
    pub(super) folds: Option<Query>,
    pub(super) indents: Indents,
    pub(super) injections: Injections,
}

impl LanguageConfig {
    /// Compiles `highlights` against `language`.
    ///
    /// # Errors
    /// Returns [`GrammarError::Query`] when the query does not compile.
    pub fn new(name: &str, language: Language, highlights: &str) -> Result<Self, GrammarError> {
        let highlights =
            Highlights::new(&language, highlights).map_err(|err| GrammarError::Query {
                name: name.to_owned(),
                message: err.to_string(),
            })?;
        Ok(Self {
            name: name.to_owned(),
            language,
            highlights,
            folds: None,
            indents: Indents::default(),
            injections: Injections::default(),
        })
    }

    /// The grammar's name (also its filetype, e.g. `rust`).
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The Tree-sitter grammar.
    #[must_use]
    pub const fn language(&self) -> &Language {
        &self.language
    }

    /// The compiled `highlights.scm` query.
    #[must_use]
    pub const fn highlights(&self) -> &Query {
        self.highlights.query()
    }

    /// The highlight group of a capture of [`Self::highlights`].
    #[must_use]
    pub fn group(&self, capture: u32) -> Option<HighlightGroup> {
        self.highlights.group(capture)
    }
}

#[derive(Debug)]
pub(super) struct Package {
    pub(super) dir: PathBuf,
    pub(super) manifest: GrammarManifest,
}

pub(super) type LoadResult = Result<Arc<LanguageConfig>, GrammarError>;

/// Finds and lazily loads grammars by name or file path.
///
/// Cheap to create: nothing is read from disk until the first lookup, and a
/// grammar is only compiled/opened the first time it is requested.
#[derive(Debug, Default)]
pub struct GrammarRegistry {
    packages_dir: Option<PathBuf>,
    pub(super) disabled: HashSet<String>,
    packages: OnceLock<Vec<Package>>,
    pub(super) loaded: Mutex<HashMap<String, LoadResult>>,
}

impl GrammarRegistry {
    /// Creates a registry for the packages under `packages_dir` (`None` = no grammars).
    #[must_use]
    pub fn new(packages_dir: Option<PathBuf>) -> Self {
        Self {
            packages_dir,
            ..Self::default()
        }
    }

    /// Turns off the named grammars without uninstalling them.
    #[must_use]
    pub fn with_disabled<I, S>(mut self, names: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.disabled = names.into_iter().map(Into::into).collect();
        self
    }

    /// Names of all installed, enabled grammars, sorted.
    #[must_use]
    pub fn available(&self) -> Vec<String> {
        self.packages()
            .iter()
            .map(|p| p.manifest.name.clone())
            .filter(|name| !self.disabled.contains(name))
            .collect()
    }

    /// Forgets the scanned package list so newly installed or removed packages are seen.
    ///
    /// Grammars that were already loaded stay loaded.
    pub fn rescan(&mut self) {
        self.packages = OnceLock::new();
        self.loaded
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|_, result| result.is_ok());
    }

    /// Detects the grammar for a file from its exact name, then its extension.
    ///
    /// Disabled grammars are skipped.
    #[must_use]
    pub fn detect(&self, path: &Path) -> Option<String> {
        let enabled = self
            .packages()
            .iter()
            .map(|p| &p.manifest)
            .filter(|m| !self.disabled.contains(&m.name));
        language_of(
            path,
            enabled.map(|m| (m.name.as_str(), &m.file_names[..], &m.file_types[..])),
        )
        .map(str::to_owned)
    }

    /// Whether `name` is installed, or turned off by the user.
    #[must_use]
    pub fn knows(&self, name: &str) -> bool {
        self.disabled.contains(name) || self.packages().iter().any(|p| p.manifest.name == name)
    }

    /// The installed, enabled grammar for a language as people write it: its
    /// name, an extension of its files (`rs`) or one of [`OTHER_NAMES`].
    #[must_use]
    pub(super) fn named(&self, language: &str) -> Option<String> {
        let language = OTHER_NAMES
            .iter()
            .find_map(|&(other, name)| (other == language).then_some(name))
            .unwrap_or(language);
        let enabled = || {
            let manifests = self.packages().iter().map(|p| &p.manifest);
            manifests.filter(|m| !self.disabled.contains(&m.name))
        };
        let by_extension = |m: &&GrammarManifest| {
            let mut extensions = m.file_types.iter();
            extensions.any(|t| t.eq_ignore_ascii_case(language))
        };
        enabled()
            .find(|m| m.name == language)
            .or_else(|| enabled().find(by_extension))
            .map(|m| m.name.clone())
    }

    /// Loads (once) and returns the grammar called `name`.
    ///
    /// # Errors
    /// Fails when the grammar is unknown, disabled, cannot be compiled or
    /// opened, or its highlight query is invalid. Failures are cached too, so
    /// a broken package is not recompiled on every call.
    pub fn load(&self, name: &str) -> LoadResult {
        if self.disabled.contains(name) {
            return Err(GrammarError::Disabled(name.to_owned()));
        }
        let mut loaded = self
            .loaded
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(result) = loaded.get(name) {
            return result.clone();
        }
        let result = self.load_uncached(name).map(Arc::new);
        loaded.insert(name.to_owned(), result.clone());
        result
    }

    fn load_uncached(&self, name: &str) -> Result<LanguageConfig, GrammarError> {
        let package = self
            .packages()
            .iter()
            .find(|p| p.manifest.name == name)
            .ok_or_else(|| GrammarError::NotFound(name.to_owned()))?;
        load_package(package)
    }

    /// Scans the packages directory once. Unreadable manifests are skipped with a warning.
    pub(super) fn packages(&self) -> &[Package] {
        self.packages.get_or_init(|| {
            let Some(dir) = self.packages_dir.as_deref() else {
                return Vec::new();
            };
            let Ok(entries) = std::fs::read_dir(dir) else {
                return Vec::new();
            };
            let mut packages: Vec<Package> = entries
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.is_dir() && !is_hidden(p))
                .filter_map(|dir| match read_manifest(&dir) {
                    Ok(manifest) => Some(Package { dir, manifest }),
                    Err(err) => {
                        log::warn!("skipping grammar package: {err}");
                        None
                    }
                })
                .collect();
            packages.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name));
            packages
        })
    }
}

/// The language of a file, among `(name, file names, extensions)`: by its
/// exact name, then by its extension.
pub(crate) fn language_of<'a>(
    path: &Path,
    languages: impl Iterator<Item = (&'a str, &'a [String], &'a [String])>,
) -> Option<&'a str> {
    let file_name = path.file_name()?.to_str()?;
    let ext = path.extension().and_then(|e| e.to_str());
    let mut by_ext = None;
    for (name, file_names, file_types) in languages {
        if file_names.iter().any(|n| n == file_name) {
            return Some(name);
        }
        if by_ext.is_none()
            && let Some(ext) = ext
            && file_types.iter().any(|t| t.eq_ignore_ascii_case(ext))
        {
            by_ext = Some(name);
        }
    }
    by_ext
}

/// Installs a grammar package into `packages_dir/<name>/` from a grammar's
/// source checkout (a directory with `src/parser.c` and usually `queries/`).
///
/// Copies `src/` and the queries directory (`queries`, default
/// `<source>/queries`), writes `grammar.toml`, and replaces any previous
/// install of the same name. The parser is compiled on first load.
///
/// # Errors
/// Fails when the manifest is invalid, `src/parser.c` is missing, or a copy fails.
pub fn install_package(
    packages_dir: &Path,
    source: &Path,
    queries: Option<&Path>,
    manifest: &GrammarManifest,
) -> Result<PathBuf, GrammarError> {
    let target = packages_dir.join(&manifest.name);
    let err = |message: String| GrammarError::Manifest {
        path: target.join("grammar.toml"),
        message,
    };
    validate_manifest(manifest).map_err(err)?;
    if !source.join("src").join("parser.c").is_file() {
        return Err(err(format!("{} has no src/parser.c", source.display())));
    }
    let io = |e: std::io::Error| err(e.to_string());
    if target.exists() {
        std::fs::remove_dir_all(&target).map_err(io)?;
    }
    copy_dir(&source.join("src"), &target.join("src")).map_err(io)?;
    let queries = queries.map_or_else(|| source.join("queries"), Path::to_path_buf);
    if queries.is_dir() {
        copy_dir(&queries, &target.join("queries")).map_err(io)?;
    }
    let text = toml::to_string(manifest).map_err(|e| err(e.to_string()))?;
    std::fs::write(target.join("grammar.toml"), text).map_err(io)?;
    Ok(target)
}

/// Uninstalls the grammar package `name`. Returns `false` if it was not installed.
///
/// # Errors
/// Fails when `name` is not a valid grammar name or the directory cannot be removed.
pub fn remove_package(packages_dir: &Path, name: &str) -> Result<bool, GrammarError> {
    let target = packages_dir.join(name);
    if !valid_ident(name) {
        return Err(GrammarError::NotFound(name.to_owned()));
    }
    if !target.join("grammar.toml").is_file() {
        return Ok(false);
    }
    std::fs::remove_dir_all(&target).map_err(|e| GrammarError::Manifest {
        path: target,
        message: e.to_string(),
    })?;
    Ok(true)
}

/// Copies the files and directories of `src` into `dst`.
pub(crate) fn copy_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let target = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else if file_type.is_file() {
            std::fs::copy(entry.path(), target)?;
        }
        // Symlinks are skipped so a package can never point outside itself.
    }
    Ok(())
}

/// Staging, backup and fetch directories inside a packages directory start
/// with a dot and are never packages.
fn is_hidden(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with('.'))
}

/// Opens a package's parser and compiles its queries.
fn load_package(package: &Package) -> Result<LanguageConfig, GrammarError> {
    // `tree-sitter-loader` guards compiles with a lock file keyed only by the
    // grammar name, so two same-named compiles into different directories
    // would race (one skips compiling). Serialize compiles in this process.
    static COMPILE: Mutex<()> = Mutex::new(());
    let name = &package.manifest.name;
    let load_err = |message: String| GrammarError::Load {
        name: name.clone(),
        message,
    };
    let _compiling = COMPILE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let symbol = package
        .manifest
        .symbol
        .clone()
        .unwrap_or_else(|| name.replace('-', "_"));
    let language = library::open_parser(&package.dir, &symbol, name).map_err(load_err)?;
    let highlights = highlights_source(package);
    let read_query = |file: &str| {
        std::fs::read_to_string(package.dir.join("queries").join(file)).unwrap_or_default()
    };
    Ok(with_additions(package, &language, &highlights)
        .map_or_else(|| LanguageConfig::new(name, language, &highlights), Ok)?
        .with_folds(&read_query("folds.scm"))
        .with_indents(&read_query("indents.scm"))
        .with_injections(&format!(
            "{}\n{}",
            read_query("injections.scm"),
            package
                .manifest
                .url
                .as_deref()
                .map_or("", |url| injections::additions_for(url, name))
        )))
}

/// The highlights of a package. The last pattern of a node wins, so what the
/// package inherits comes first and its own patterns after it.
fn highlights_source(package: &Package) -> String {
    let read = |dir: &Path| std::fs::read_to_string(dir.join("queries").join("highlights.scm"));
    let mut source = String::new();
    for parent in &package.manifest.inherits {
        if let Ok(text) = read(&package.dir.with_file_name(parent)) {
            source.push_str(&text);
            source.push('\n');
        } else {
            let name = &package.manifest.name;
            log::warn!("grammar `{name}` inherits `{parent}`, which is not installed");
        }
    }
    source.push_str(&read(&package.dir).unwrap_or_default());
    source
}

/// The package with Ruvi's own patterns after its `highlights`. `None` when
/// Ruvi has none for its repository, or they don't fit this version of it.
fn with_additions(
    package: &Package,
    language: &Language,
    highlights: &str,
) -> Option<LanguageConfig> {
    let GrammarManifest { name, url, .. } = &package.manifest;
    let additions = additions_for(url.as_deref()?)?;
    LanguageConfig::new(
        name,
        language.clone(),
        &format!("{highlights}\n{additions}"),
    )
    .map_err(|err| log::warn!("coloring `{name}` without Ruvi's own patterns: {err}"))
    .ok()
}
