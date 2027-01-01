//! Package layer: a catalog of known packages, pinned git fetching, and
//! installation into Ruvi's data directory.
//!
//! Kinds: Tree-sitter grammars ([`GrammarSpec`], pinned commits, [`prebuilt`]
//! or compiled here), language servers ([`servers`], pinned downloads or `cargo install`),
//! [`plugins`] and their [`sidecars`] (pinned releases, never built).
//! Fetching only ever runs `git` through [`std::process::Command`] (no
//! shell, not in the open folder), checks out the exact pinned commit, and
//! verifies it.

use crate::persistence::create_private_dir;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub mod config_files;
pub mod debuggers;
mod download;
mod git;
pub mod guard;
mod licenses;
mod limits;
pub mod lock;
pub mod manager;
mod missing;
pub mod plugin_manifest;
pub mod plugins;
pub mod prebuilt;
pub mod programs;
mod programs_pinned;
mod queries;
pub mod servers;
pub mod service_access;
pub mod service_ignore;
pub mod services;
pub mod sidecars;
pub mod status;
pub mod store;

use crate::treesitter::{
    GrammarDownload, GrammarManifest, GrammarRegistry, PACKAGE_FORMAT, drop_source,
    install_package, read_manifest,
};
use queries::ExtraQueries;

/// Package names are used as directory names, so they are restricted to
/// non-empty ASCII `[A-Za-z0-9_-]` without a leading `.` or `-`.
#[must_use]
pub fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(['.', '-'])
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Errors from reading catalogs, fetching or installing packages.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PackageError {
    /// The catalog file is not valid TOML or has invalid entries.
    #[error("invalid package catalog: {0}")]
    Catalog(String),
    /// No catalog entry has this name.
    #[error("unknown package `{0}` (not in the catalog)")]
    Unknown(String),
    /// The package to update is not installed.
    #[error("`{0}` is not installed")]
    NotInstalled(String),
    /// `packages.lock` cannot be read or written.
    #[error("packages.lock: {0}")]
    Lock(String),
    /// No previous version is kept to roll back to.
    #[error("`{0}` has no previous version to roll back to")]
    NoPrevious(String),
    /// Another Ruvi is changing packages right now.
    #[error("another Ruvi is installing packages; try again when it finishes")]
    Busy,
    /// Running `git` failed.
    #[error("git failed for {url}: {message}")]
    Git {
        /// Repository URL.
        url: String,
        /// What went wrong (stderr or I/O error).
        message: String,
    },
    /// The fetched commit is not the pinned one.
    #[error("{url}: expected commit {expected}, got {actual}")]
    RevMismatch {
        /// Repository URL.
        url: String,
        /// Pinned commit.
        expected: String,
        /// Commit actually checked out.
        actual: String,
    },
    /// A `[plugin.<name>]` table is not valid.
    #[error("plugin `{name}`: {message}")]
    Plugin {
        /// Plugin name as written.
        name: String,
        /// What is wrong.
        message: String,
    },
    /// Ruvi has no way to install this server; the user has to (the message
    /// says how). Not a failure: Ruvi uses the server once it is in `$PATH`.
    #[error("{message}")]
    NotInstallable {
        /// Server name.
        name: String,
        /// What to tell the user.
        message: String,
    },
    /// Copying files or compiling the package failed.
    #[error("installing `{name}` failed: {message}")]
    Install {
        /// Package name.
        name: String,
        /// What went wrong.
        message: String,
    },
}

/// A git repository pinned to one commit.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct GitSource {
    /// Clone URL (`https://...`, or a local path in tests).
    pub url: String,
    /// Full 40-character commit hash to check out.
    pub rev: String,
    /// Human-readable tag the commit corresponds to (informational).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
}

impl GitSource {
    /// Fetches exactly `rev` (depth 1) into the empty or missing directory `dest`.
    ///
    /// # Errors
    /// Fails when `git` is missing, the fetch fails or is too large, or the
    /// checked-out commit differs from `rev`.
    pub fn fetch(&self, dest: &Path) -> Result<(), PackageError> {
        self.fetch_within(dest, &limits::PACKAGE_LIMITS)
    }

    fn fetch_within(&self, dest: &Path, limits: &limits::Limits) -> Result<(), PackageError> {
        let git_err = |message: String| PackageError::Git {
            url: self.url.clone(),
            message,
        };
        let is_hash = self.rev.len() == 40 && self.rev.chars().all(|c| c.is_ascii_hexdigit());
        if !is_hash {
            return Err(git_err(format!("`{}` is not a full commit hash", self.rev)));
        }
        if self.url.starts_with('-') {
            return Err(git_err("invalid repository url".into()));
        }
        std::fs::create_dir_all(dest).map_err(|e| git_err(e.to_string()))?;
        let git = |args: &[&str]| git::git_within(dest, &self.url, args, limits);
        git(&["init", "--quiet"])?;
        git::fetch_within(dest, &self.url, &self.rev, limits)?;
        git(&["checkout", "--quiet", "--detach", "FETCH_HEAD"])?;
        let actual = git(&["rev-parse", "HEAD"])?;
        if !actual.eq_ignore_ascii_case(&self.rev) {
            return Err(PackageError::RevMismatch {
                url: self.url.clone(),
                expected: self.rev.clone(),
                actual,
            });
        }
        Ok(())
    }
}

/// Catalog entry for a Tree-sitter grammar package.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GrammarSpec {
    /// Grammar / filetype name.
    pub name: String,
    /// Where to fetch it from.
    #[serde(flatten)]
    pub git: GitSource,
    /// Directory inside the repository that contains `src/parser.c` (default: root).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Directory inside the repository with `highlights.scm` (default: `<path>/queries`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queries: Option<String>,
    /// File extensions handled by this grammar.
    #[serde(default)]
    pub file_types: Vec<String>,
    /// Exact file names handled by this grammar.
    #[serde(default)]
    pub file_names: Vec<String>,
    /// C symbol suffix when it differs from `name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    /// Grammars whose highlights are appended to this one's (also installed).
    #[serde(default)]
    pub inherits: Vec<String>,
    /// Grammars installed alongside this one (for example injected languages).
    #[serde(default)]
    pub requires: Vec<String>,
}

impl GrammarSpec {
    fn manifest(&self) -> GrammarManifest {
        GrammarManifest {
            name: self.name.clone(),
            file_types: self.file_types.clone(),
            file_names: self.file_names.clone(),
            symbol: self.symbol.clone(),
            inherits: self.inherits.clone(),
            format: 0,
            url: Some(self.git.url.clone()),
            rev: Some(self.git.rev.clone()),
            queries_rev: None,
            download: BTreeMap::new(),
        }
    }
}

/// A shared repository of extra query files (`folds.scm`, `indents.scm`)
/// laid out as `<path>/<grammar>/<file>`, such as nvim-treesitter's.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct QuerySource {
    /// Where to fetch it from.
    #[serde(flatten)]
    pub git: GitSource,
    /// Directory inside the repository holding one folder per grammar.
    pub path: String,
    /// Query files to copy when the grammar repository lacks them.
    pub files: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogFile {
    #[serde(default)]
    queries: Option<QuerySource>,
    #[serde(default)]
    grammar: Vec<GrammarSpec>,
}

/// The set of packages Ruvi knows how to install.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Catalog {
    queries: Option<QuerySource>,
    grammars: BTreeMap<String, GrammarSpec>,
    prebuilt: Vec<lock::LockedGrammar>,
}

impl Catalog {
    /// Ruvi's built-in catalog (`catalog.toml`, pinned commits of official grammars).
    #[must_use]
    pub fn builtin() -> Self {
        Self::from_toml(include_str!("catalog.toml"))
            .unwrap_or_default()
            .with_prebuilt(prebuilt::builtin())
    }

    /// Uses `prebuilt` as the list of compiled packages; an empty one means
    /// that every grammar is compiled here.
    #[must_use]
    pub fn with_prebuilt(mut self, prebuilt: Vec<lock::LockedGrammar>) -> Self {
        self.prebuilt = prebuilt;
        self
    }

    /// Parses a catalog in the `catalog.toml` format.
    ///
    /// # Errors
    /// Returns [`PackageError::Catalog`] for invalid TOML, fields or names.
    pub fn from_toml(text: &str) -> Result<Self, PackageError> {
        let file: CatalogFile =
            toml::from_str(text).map_err(|e| PackageError::Catalog(e.to_string()))?;
        let mut catalog = Self {
            queries: file.queries,
            ..Self::default()
        };
        for spec in file.grammar {
            if !valid_name(&spec.name) {
                return Err(PackageError::Catalog(format!(
                    "invalid name `{}`",
                    spec.name
                )));
            }
            catalog.grammars.insert(spec.name.clone(), spec);
        }
        Ok(catalog)
    }

    /// Adds or replaces entries from `other` (user catalogs override the built-in one).
    pub fn merge(&mut self, other: Self) {
        if other.queries.is_some() {
            self.queries = other.queries;
        }
        // A compiled package was built from the entry that `other` replaces.
        self.prebuilt
            .retain(|p| !other.grammars.contains_key(&p.name));
        self.grammars.extend(other.grammars);
    }

    /// The shared extra-query source, if any.
    #[must_use]
    pub const fn query_source(&self) -> Option<&QuerySource> {
        self.queries.as_ref()
    }

    /// Looks up a grammar entry.
    #[must_use]
    pub fn grammar(&self, name: &str) -> Option<&GrammarSpec> {
        self.grammars.get(name)
    }

    /// Names of all grammars in the catalog, sorted.
    #[must_use]
    pub fn grammar_names(&self) -> Vec<&str> {
        self.grammars.keys().map(String::as_str).collect()
    }

    /// `name` plus everything it inherits or requires, dependencies first.
    ///
    /// # Errors
    /// Returns [`PackageError::Unknown`] if any of them is not in the catalog.
    pub fn grammar_install_order(&self, name: &str) -> Result<Vec<&GrammarSpec>, PackageError> {
        self.grammar_install_order_many(&[name])
    }

    /// Every grammar in `names` plus everything they inherit or require,
    /// deduplicated and ordered with dependencies first.
    ///
    /// # Errors
    /// Returns [`PackageError::Unknown`] if any grammar or dependency is not in
    /// the catalog.
    pub fn grammar_install_order_many(
        &self,
        names: &[&str],
    ) -> Result<Vec<&GrammarSpec>, PackageError> {
        fn visit<'a>(
            catalog: &'a Catalog,
            name: &str,
            order: &mut Vec<&'a GrammarSpec>,
        ) -> Result<(), PackageError> {
            if order.iter().any(|s| s.name == name) {
                return Ok(());
            }
            let spec = catalog
                .grammar(name)
                .ok_or_else(|| PackageError::Unknown(name.to_owned()))?;
            // Mark before recursing so cycles terminate.
            order.push(spec);
            let at = order.len() - 1;
            for dep in spec.inherits.iter().chain(&spec.requires) {
                visit(catalog, dep, order)?;
            }
            // Move `spec` after its dependencies.
            let spec = order.remove(at);
            order.push(spec);
            Ok(())
        }
        let mut order = Vec::new();
        for &name in names {
            visit(self, name, &mut order)?;
        }
        Ok(order)
    }
}

/// Fetches, installs and compiles grammar `name` (and its dependencies) into
/// `packages_dir`, taking each grammar's commit from `lock` when it has one
/// (so a lockfile reproduces exact versions) and from the catalog otherwise.
///
/// Returns the names that were installed, dependencies first. A grammar with
/// no [`prebuilt`] package is compiled right away, so opening a file never
/// waits on the C compiler.
///
/// Atomic: everything is fetched, checked, assembled and compiled in a staging
/// directory first. Only when every grammar of the batch built does each one
/// replace its installed version, which is kept as the previous version
/// (see [`store`]). Any failure leaves the installed grammars untouched.
///
/// # Errors
/// Fails if a grammar is unknown, cannot be fetched, or does not compile.
pub fn install_grammar_pinned(
    catalog: &Catalog,
    packages_dir: &Path,
    name: &str,
    lock: Option<&lock::Lockfile>,
) -> Result<Vec<String>, PackageError> {
    install_grammars_pinned(catalog, packages_dir, &[name], lock)
}

/// Batch version of [`install_grammar_pinned`]: installs every grammar in
/// `names` and their transitive dependencies in one atomic staging batch,
/// deduplicating shared dependencies and reusing a single shared query
/// checkout across the batch.
///
/// # Errors
/// Fails if any grammar is unknown, cannot be fetched, or does not compile.
pub fn install_grammars_pinned(
    catalog: &Catalog,
    packages_dir: &Path,
    names: &[&str],
    lock: Option<&lock::Lockfile>,
) -> Result<Vec<String>, PackageError> {
    let Some(&first) = names.first() else {
        return Ok(Vec::new());
    };
    let order = catalog.grammar_install_order_many(names)?;
    let io_err = |e: std::io::Error| PackageError::Install {
        name: first.to_owned(),
        message: e.to_string(),
    };
    let staging = store::staging_dir(packages_dir).map_err(io_err)?;
    let mut extra = ExtraQueries::new(catalog.query_source(), staging.path());
    install_grammars_staged(
        catalog,
        packages_dir,
        staging.path(),
        &order,
        lock,
        &mut extra,
    )
}

fn install_grammars_staged(
    catalog: &Catalog,
    packages_dir: &Path,
    staging: &Path,
    order: &[&GrammarSpec],
    lock: Option<&lock::Lockfile>,
    extra: &mut ExtraQueries<'_>,
) -> Result<Vec<String>, PackageError> {
    let mut built = Vec::new();
    for &spec in order {
        let locked = lock.and_then(|l| l.grammar(&spec.name));
        let mut spec = spec.clone();
        if let Some(locked) = locked {
            spec.git.url.clone_from(&locked.url);
            spec.git.rev.clone_from(&locked.rev);
            spec.git.tag = None;
        }
        let known = prebuilt::find(catalog, &spec, locked);
        let download = known.as_ref().map(|k| k.download.clone());
        let download = download.unwrap_or_default();
        let (dir, queries_rev) = if let Some(here) = download.get(&servers::current_platform()) {
            let dir = prebuilt::install(&spec, here, staging)?;
            (dir, known.and_then(|k| k.queries_rev))
        } else {
            let dir = install_one(&spec, staging)?;
            let rev = locked.and_then(|l| l.queries_rev.as_deref());
            let queries_rev = extra.add_missing(&spec.name, &dir, rev)?;
            (dir, queries_rev)
        };
        stamp_current_format(&spec, &dir, queries_rev, download)?;
        built.push(spec.name.clone());
    }
    // Compile and open in the staging directory, so a grammar that does not
    // build or open is never installed.
    let registry = GrammarRegistry::new(Some(staging.to_path_buf()));
    for built_name in &built {
        registry
            .load(built_name)
            .map_err(|e| PackageError::Install {
                name: built_name.clone(),
                message: e.to_string(),
            })?;
    }
    for built_name in &built {
        let staged = staging.join(built_name);
        drop_source(&staged)
            .and_then(|()| store::commit(packages_dir, built_name, &staged))
            // A version installed before sources were dropped still has one.
            .and_then(|()| drop_source(&store::prev_path(packages_dir, built_name)))
            .map_err(|e| PackageError::Install {
                name: built_name.clone(),
                message: e.to_string(),
            })?;
    }
    Ok(built)
}

/// Whether `<packages_dir>/<name>` holds a compiled package whose `grammar.toml`
/// matches `catalog`'s current `url`, `rev`, [`PACKAGE_FORMAT`], and
/// `queries_rev`.
#[must_use]
pub fn grammar_is_current(catalog: &Catalog, packages_dir: &Path, name: &str) -> bool {
    let Some(spec) = catalog.grammar(name) else {
        return false;
    };
    let dir = packages_dir.join(name);
    let Ok(manifest) = read_manifest(&dir) else {
        return false;
    };
    if manifest.name != spec.name
        || manifest.format != PACKAGE_FORMAT
        || manifest.url.as_deref() != Some(spec.git.url.as_str())
        || manifest.rev.as_deref() != Some(spec.git.rev.as_str())
    {
        return false;
    }
    let queries_ok = match (manifest.queries_rev.as_deref(), catalog.query_source()) {
        (Some(rev), Some(source)) => rev == source.git.rev,
        (None, Some(source)) => source
            .files
            .iter()
            .all(|f| dir.join("queries").join(f).is_file()),
        (None, None) => true,
        (Some(_), None) => false,
    };
    if !queries_ok {
        return false;
    }
    std::fs::read_dir(dir.join("lib"))
        .is_ok_and(|mut entries| entries.any(|e| e.is_ok_and(|e| e.path().is_file())))
}

/// Installed grammars that come from `catalog` but were installed with an
/// older package layout than [`PACKAGE_FORMAT`] (for example before fold
/// queries were added), so they should be reinstalled.
///
/// Packages that are not in the catalog are left alone: there is nothing to
/// reinstall them from.
#[must_use]
pub fn outdated_grammars(catalog: &Catalog, packages_dir: &Path) -> Vec<String> {
    installed_catalog_grammars(catalog, packages_dir)
        .into_iter()
        .filter(|(_, format)| *format < PACKAGE_FORMAT)
        .map(|(name, _)| name)
        .collect()
}

/// `(name, format)` of every installed package that the catalog knows, sorted.
fn installed_catalog_grammars(catalog: &Catalog, packages_dir: &Path) -> Vec<(String, u32)> {
    let Ok(entries) = std::fs::read_dir(packages_dir) else {
        return Vec::new();
    };
    let mut found: Vec<(String, u32)> = entries
        .filter_map(Result::ok)
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .filter_map(|e| read_manifest(&e.path()).ok())
        .filter(|m| catalog.grammar(&m.name).is_some())
        .map(|m| (m.name, m.format))
        .collect();
    found.sort();
    found
}

/// Marks a fully built package with the current [`PACKAGE_FORMAT`] and
/// the exact sources it was built from.
fn stamp_current_format(
    spec: &GrammarSpec,
    dir: &Path,
    queries_rev: Option<String>,
    download: BTreeMap<String, GrammarDownload>,
) -> Result<(), PackageError> {
    let manifest = GrammarManifest {
        format: PACKAGE_FORMAT,
        queries_rev,
        download,
        ..spec.manifest()
    };
    let install_err = |message: String| PackageError::Install {
        name: spec.name.clone(),
        message,
    };
    let text = toml::to_string(&manifest).map_err(|e| install_err(e.to_string()))?;
    std::fs::write(dir.join("grammar.toml"), text).map_err(|e| install_err(e.to_string()))
}

fn install_one(spec: &GrammarSpec, packages_dir: &Path) -> Result<PathBuf, PackageError> {
    let install_err = |message: String| PackageError::Install {
        name: spec.name.clone(),
        message,
    };
    create_private_dir(packages_dir).map_err(|e| install_err(e.to_string()))?;
    // Fetch next to the destination so the final copy never crosses filesystems.
    let checkout = tempfile::Builder::new()
        .prefix(".fetch-")
        .tempdir_in(packages_dir)
        .map_err(|e| install_err(e.to_string()))?;
    spec.git.fetch(checkout.path())?;

    let inside = |rel: Option<&str>, default: &Path| -> Result<PathBuf, PackageError> {
        let Some(rel) = rel else {
            return Ok(default.to_path_buf());
        };
        let rel = Path::new(rel);
        if rel.is_absolute()
            || rel
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(install_err(format!(
                "path `{}` escapes the repository",
                rel.display()
            )));
        }
        Ok(checkout.path().join(rel))
    };
    let source = inside(spec.path.as_deref(), checkout.path())?;
    let queries = inside(spec.queries.as_deref(), &source.join("queries"))?;
    let package = install_package(packages_dir, &source, Some(&queries), &spec.manifest())
        .map_err(|e| install_err(e.to_string()))?;
    licenses::keep(checkout.path(), &spec.git.url, &package)
        .map_err(|e| install_err(e.to_string()))?;
    Ok(package)
}

#[cfg(test)]
mod tests;
