//! Package layer: a catalog of known packages, pinned git fetching, and
//! installation into Ruvi's data directory.
//!
//! Package kinds: Tree-sitter grammars ([`GrammarSpec`], fetched from pinned
//! git commits and compiled) and language servers ([`servers`], pinned
//! release downloads or crates built with `cargo install`). Both install under Ruvi's data
//! directory and are listed, installed and removed the same way.
//!
//! Fetching only ever runs `git` through [`std::process::Command`] (no
//! shell), checks out the exact pinned commit, and verifies it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

mod download;
pub mod lock;
pub mod manager;
pub mod plugin_manifest;
pub mod plugins;
pub mod servers;
pub mod status;
pub mod store;

use crate::treesitter::{
    GrammarManifest, GrammarRegistry, PACKAGE_FORMAT, install_package, read_manifest,
};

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
    /// A `[[plugin]]` entry is not valid.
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
    /// Fails when `git` is missing, the fetch fails, or the checked-out
    /// commit differs from `rev`.
    pub fn fetch(&self, dest: &Path) -> Result<(), PackageError> {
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
        let git = |args: &[&str]| -> Result<String, PackageError> {
            let output = Command::new("git")
                .arg("-C")
                .arg(dest)
                // Never run hooks or prompt for credentials while fetching packages.
                .args([
                    "-c",
                    "core.hooksPath=/dev/null",
                    "-c",
                    "advice.detachedHead=false",
                ])
                .args(args)
                .env("GIT_TERMINAL_PROMPT", "0")
                .output()
                .map_err(|e| git_err(format!("could not run git: {e}")))?;
            if output.status.success() {
                Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
            } else {
                Err(git_err(
                    String::from_utf8_lossy(&output.stderr).trim().to_owned(),
                ))
            }
        };
        git(&["init", "--quiet"])?;
        git(&[
            "fetch", "--quiet", "--depth", "1", "--", &self.url, &self.rev,
        ])?;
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
}

impl Catalog {
    /// Ruvi's built-in catalog (`catalog.toml`, pinned commits of official grammars).
    #[must_use]
    pub fn builtin() -> Self {
        Self::from_toml(include_str!("catalog.toml")).unwrap_or_default()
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
            let valid = |s: &str| {
                !s.is_empty()
                    && s.chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            };
            if !valid(&spec.name) {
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
        visit(self, name, &mut order)?;
        Ok(order)
    }
}

/// Fetches, installs and compiles grammar `name` (and its dependencies) into `packages_dir`.
///
/// Returns the names that were installed, dependencies first. Each grammar
/// is compiled right away so opening a file never waits on the C compiler.
///
/// # Errors
/// Fails if a grammar is unknown, cannot be fetched, or does not compile.
pub fn install_grammar(
    catalog: &Catalog,
    packages_dir: &Path,
    name: &str,
) -> Result<Vec<String>, PackageError> {
    install_grammar_pinned(catalog, packages_dir, name, None)
}

/// [`install_grammar`], taking each grammar's commit from `lock` when it
/// has one (so a lockfile reproduces exact versions) and from the catalog
/// otherwise.
///
/// Atomic: everything is fetched, assembled and compiled in a staging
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
    let order = catalog.grammar_install_order(name)?;
    let io_err = |e: std::io::Error| PackageError::Install {
        name: name.to_owned(),
        message: e.to_string(),
    };
    let staging = store::staging_dir(packages_dir).map_err(io_err)?;
    let mut extra = ExtraQueries::new(catalog.query_source(), staging.path());
    let mut built = Vec::new();
    for spec in order {
        let locked = lock.and_then(|l| l.grammar(&spec.name));
        let mut spec = spec.clone();
        if let Some(locked) = locked {
            spec.git.url.clone_from(&locked.url);
            spec.git.rev.clone_from(&locked.rev);
            spec.git.tag = None;
        }
        let dir = install_one(&spec, staging.path())?;
        let queries_rev = extra.add_missing(
            &spec.name,
            &dir.join("queries"),
            locked.and_then(|l| l.queries_rev.as_deref()),
        )?;
        stamp_current_format(&spec, &dir, queries_rev)?;
        built.push(spec.name.clone());
    }
    // Compile in the staging directory so a grammar that does not build is
    // never installed.
    let registry = GrammarRegistry::new(Some(staging.path().to_path_buf()));
    for built_name in &built {
        registry
            .load(built_name)
            .map_err(|e| PackageError::Install {
                name: built_name.clone(),
                message: e.to_string(),
            })?;
    }
    drop(extra);
    for built_name in &built {
        store::commit(packages_dir, built_name, &staging.path().join(built_name)).map_err(|e| {
            PackageError::Install {
                name: built_name.clone(),
                message: e.to_string(),
            }
        })?;
    }
    Ok(built)
}

/// Reinstalls the installed grammars `names` (`all` = every installed
/// catalog grammar) from the catalog, replacing their packages.
///
/// Returns the names that were reinstalled. Grammars that are not installed
/// are reported as [`PackageError::NotInstalled`].
///
/// # Errors
/// Fails on the first grammar that is not installed, unknown, or fails to install.
pub fn update_grammars(
    catalog: &Catalog,
    packages_dir: &Path,
    names: &[String],
) -> Result<Vec<String>, PackageError> {
    let targets: Vec<String> = if names.iter().any(|n| n == "all") {
        installed_catalog_grammars(catalog, packages_dir)
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    } else {
        for name in names {
            if read_manifest(&packages_dir.join(name)).is_err() {
                return Err(PackageError::NotInstalled(name.clone()));
            }
        }
        names.to_vec()
    };
    let mut updated: Vec<String> = Vec::new();
    for name in &targets {
        if updated.contains(name) {
            continue; // already reinstalled as a dependency
        }
        for done in install_grammar(catalog, packages_dir, name)? {
            if !updated.contains(&done) {
                updated.push(done);
            }
        }
    }
    Ok(updated)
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
) -> Result<(), PackageError> {
    let manifest = GrammarManifest {
        format: PACKAGE_FORMAT,
        queries_rev,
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
    std::fs::create_dir_all(packages_dir).map_err(|e| install_err(e.to_string()))?;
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
    install_package(packages_dir, &source, Some(&queries), &spec.manifest())
        .map_err(|e| install_err(e.to_string()))
}

/// Lazily fetched [`QuerySource`] checkouts (one per commit), shared by
/// one install batch.
struct ExtraQueries<'a> {
    source: Option<&'a QuerySource>,
    packages_dir: &'a Path,
    checkouts: BTreeMap<String, tempfile::TempDir>,
}

impl<'a> ExtraQueries<'a> {
    const fn new(source: Option<&'a QuerySource>, packages_dir: &'a Path) -> Self {
        Self {
            source,
            packages_dir,
            checkouts: BTreeMap::new(),
        }
    }

    /// Copies the source's query files for `grammar` into `queries_dir`
    /// unless the grammar repository already shipped them. `rev` overrides
    /// the source's pinned commit (from a lockfile).
    ///
    /// Returns the commit the files came from, or `None` when nothing was needed.
    fn add_missing(
        &mut self,
        grammar: &str,
        queries_dir: &Path,
        rev: Option<&str>,
    ) -> Result<Option<String>, PackageError> {
        let Some(source) = self.source else {
            return Ok(None);
        };
        let missing: Vec<&String> = source
            .files
            .iter()
            .filter(|f| is_plain_file_name(f) && !queries_dir.join(f).exists())
            .collect();
        if missing.is_empty() {
            return Ok(None);
        }
        let install_err = |message: String| PackageError::Install {
            name: grammar.to_owned(),
            message,
        };
        let git = GitSource {
            rev: rev.unwrap_or(&source.git.rev).to_owned(),
            ..source.git.clone()
        };
        if !self.checkouts.contains_key(&git.rev) {
            let dir = tempfile::Builder::new()
                .prefix(".fetch-queries-")
                .tempdir_in(self.packages_dir)
                .map_err(|e| install_err(e.to_string()))?;
            git.fetch(dir.path())?;
            self.checkouts.insert(git.rev.clone(), dir);
        }
        let Some(checkout) = self.checkouts.get(&git.rev) else {
            return Ok(None);
        };
        let rel = Path::new(&source.path);
        if rel.is_absolute()
            || rel
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(install_err(format!(
                "query path `{}` escapes the repository",
                rel.display()
            )));
        }
        let root = checkout.path().join(rel);
        std::fs::create_dir_all(queries_dir).map_err(|e| install_err(e.to_string()))?;
        for file in missing {
            if let Some(text) = resolve_inherited_query(&root, grammar, file, 0) {
                std::fs::write(queries_dir.join(file), text)
                    .map_err(|e| install_err(e.to_string()))?;
            }
        }
        Ok(Some(git.rev))
    }
}

#[expect(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "query files must end in lowercase `.scm`, exactly"
)]
fn is_plain_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.ends_with(".scm")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        && !name.starts_with('.')
}

/// Reads `<root>/<lang>/<file>` and prepends every `; inherits: a,(b)` parent,
/// recursively, so the installed query is self-contained.
fn resolve_inherited_query(root: &Path, lang: &str, file: &str, depth: usize) -> Option<String> {
    let valid = !lang.is_empty() && lang.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if depth > 8 || !valid {
        return None;
    }
    let own = std::fs::read_to_string(root.join(lang).join(file)).ok()?;
    let mut out = String::new();
    for line in own.lines().take_while(|l| l.starts_with(';')) {
        let Some(list) = line.strip_prefix("; inherits:") else {
            continue;
        };
        for parent in list.split(',') {
            let parent = parent.trim().trim_start_matches('(').trim_end_matches(')');
            if let Some(text) = resolve_inherited_query(root, parent, file, depth + 1) {
                out.push_str(&text);
                out.push('\n');
            }
        }
    }
    out.push_str(&own);
    Some(out)
}

#[cfg(test)]
mod tests;
