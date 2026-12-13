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
//! ```
//!
//! The parser is compiled once with the system C compiler and cached in
//! `lib/`; later loads just open the cached library, and only when a file of
//! that language is opened. Removing the directory uninstalls the language;
//! listing it in `disabled` turns it off without removing it.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use tree_sitter::{Language, Query};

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

/// A grammar together with its compiled queries.
#[derive(Debug)]
pub struct LanguageConfig {
    name: String,
    language: Language,
    highlights: Query,
    folds: Option<Query>,
}

impl LanguageConfig {
    /// Compiles `highlights` against `language`.
    ///
    /// # Errors
    /// Returns [`GrammarError::Query`] when the query does not compile.
    pub fn new(name: &str, language: Language, highlights: &str) -> Result<Self, GrammarError> {
        let highlights = Query::new(&language, highlights).map_err(|err| GrammarError::Query {
            name: name.to_owned(),
            message: err.to_string(),
        })?;
        Ok(Self {
            name: name.to_owned(),
            language,
            highlights,
            folds: None,
        })
    }

    /// Adds a `folds.scm` query. A query that does not compile (for example
    /// one written for another grammar version) is logged and ignored, so
    /// highlighting still works without folds.
    #[must_use]
    pub fn with_folds(mut self, folds: &str) -> Self {
        if folds.trim().is_empty() {
            return self;
        }
        match Query::new(&self.language, folds) {
            Ok(query) => self.folds = Some(query),
            Err(err) => tracing::warn!("ignoring folds.scm for `{}`: {err}", self.name),
        }
        self
    }

    /// The compiled `folds.scm` query, if the package has a valid one.
    #[must_use]
    pub const fn folds(&self) -> Option<&Query> {
        self.folds.as_ref()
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
        &self.highlights
    }
}

/// `grammar.toml` contents of an installed grammar package.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GrammarManifest {
    /// Grammar / filetype name, e.g. `python`.
    pub name: String,
    /// File extensions without the dot, e.g. `["py", "pyi"]`.
    #[serde(default)]
    pub file_types: Vec<String>,
    /// Exact file names, e.g. `["SConstruct"]`.
    #[serde(default)]
    pub file_names: Vec<String>,
    /// C symbol suffix when it differs from `name` (`tree_sitter_<symbol>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    /// Installed grammars whose `highlights.scm` is appended to this one's
    /// (C++ reuses C, TypeScript reuses JavaScript).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inherits: Vec<String>,
    /// Package layout version the package was installed with. Packages from
    /// before stamping read as `0`; anything below [`PACKAGE_FORMAT`] is
    /// outdated and gets reinstalled.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub format: u32,
    /// Repository the grammar was fetched from (recorded in `packages.lock`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Exact commit the grammar was built from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<String>,
    /// Commit of the shared query repository used for missing queries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queries_rev: Option<String>,
}

/// Current grammar package layout version.
///
/// Bump it whenever installs start producing something old packages lack,
/// so those packages are reinstalled: `2` added the catalog's extra queries
/// (`folds.scm`, `indents.scm`); `3` records the exact source commits
/// (`url`, `rev`, `queries_rev`) for `packages.lock`.
pub const PACKAGE_FORMAT: u32 = 3;

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's skip_serializing_if signature
const fn is_zero(n: &u32) -> bool {
    *n == 0
}

#[derive(Debug)]
struct Package {
    dir: PathBuf,
    manifest: GrammarManifest,
}

type LoadResult = Result<Arc<LanguageConfig>, GrammarError>;

/// Finds and lazily loads grammars by name or file path.
///
/// Cheap to create: nothing is read from disk until the first lookup, and a
/// grammar is only compiled/opened the first time it is requested.
#[derive(Debug, Default)]
pub struct GrammarRegistry {
    packages_dir: Option<PathBuf>,
    disabled: HashSet<String>,
    packages: OnceLock<Vec<Package>>,
    loaded: Mutex<HashMap<String, LoadResult>>,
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
        let file_name = path.file_name()?.to_str()?;
        let ext = path.extension().and_then(|e| e.to_str());
        let enabled = self
            .packages()
            .iter()
            .map(|p| &p.manifest)
            .filter(|m| !self.disabled.contains(&m.name));
        let mut by_ext = None;
        for manifest in enabled {
            if manifest.file_names.iter().any(|n| n == file_name) {
                return Some(manifest.name.clone());
            }
            if by_ext.is_none()
                && let Some(ext) = ext
                && manifest
                    .file_types
                    .iter()
                    .any(|t| t.eq_ignore_ascii_case(ext))
            {
                by_ext = Some(manifest.name.clone());
            }
        }
        by_ext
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
    fn packages(&self) -> &[Package] {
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
                        tracing::warn!("skipping grammar package: {err}");
                        None
                    }
                })
                .collect();
            packages.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name));
            packages
        })
    }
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

fn copy_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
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

fn valid_ident(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn validate_manifest(manifest: &GrammarManifest) -> Result<(), String> {
    if !valid_ident(&manifest.name) {
        return Err(format!("invalid grammar name `{}`", manifest.name));
    }
    if let Some(symbol) = &manifest.symbol
        && !valid_ident(symbol)
    {
        return Err(format!("invalid symbol `{symbol}`"));
    }
    if let Some(bad) = manifest.inherits.iter().find(|n| !valid_ident(n)) {
        return Err(format!("invalid inherited grammar `{bad}`"));
    }
    Ok(())
}

/// Reads and validates `<dir>/grammar.toml`.
///
/// # Errors
/// Returns [`GrammarError::Manifest`] when the file is missing or invalid.
pub fn read_manifest(dir: &Path) -> Result<GrammarManifest, GrammarError> {
    let path = dir.join("grammar.toml");
    let err = |message: String| GrammarError::Manifest {
        path: path.clone(),
        message,
    };
    let text = std::fs::read_to_string(&path).map_err(|e| err(e.to_string()))?;
    let manifest: GrammarManifest = toml::from_str(&text).map_err(|e| err(e.to_string()))?;
    let valid_ident = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    if !valid_ident(&manifest.name) {
        return Err(err(format!("invalid grammar name `{}`", manifest.name)));
    }
    if let Some(symbol) = &manifest.symbol
        && !valid_ident(symbol)
    {
        return Err(err(format!("invalid symbol `{symbol}`")));
    }
    Ok(manifest)
}

/// Compiles (if the cached library is missing or stale) and opens a package's parser.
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
    let src = package.dir.join("src");
    let loader = tree_sitter_loader::Loader::with_parser_lib_path(package.dir.join("lib"));
    let mut config = tree_sitter_loader::CompileConfig::new(&src, None, None);
    config.name = package
        .manifest
        .symbol
        .clone()
        .unwrap_or_else(|| name.replace('-', "_"));
    let language = loader
        .load_language_at_path_with_name(config)
        .map_err(|e| load_err(format!("{e:#}")))?;
    // Own patterns first so they take precedence over inherited ones.
    let read_highlights =
        |dir: &Path| std::fs::read_to_string(dir.join("queries").join("highlights.scm"));
    let mut highlights = read_highlights(&package.dir).unwrap_or_default();
    for parent in &package.manifest.inherits {
        let parent_dir = package.dir.parent().unwrap_or(&package.dir).join(parent);
        match read_highlights(&parent_dir) {
            Ok(text) => {
                highlights.push('\n');
                highlights.push_str(&text);
            }
            Err(_) => {
                tracing::warn!("grammar `{name}` inherits `{parent}`, which is not installed");
            }
        }
    }
    let folds =
        std::fs::read_to_string(package.dir.join("queries").join("folds.scm")).unwrap_or_default();
    Ok(LanguageConfig::new(name, language, &highlights)?.with_folds(&folds))
}
