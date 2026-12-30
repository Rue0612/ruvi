//! `grammar.toml`: what an installed grammar package says about itself.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::GrammarError;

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
    /// The compiled package of this commit, per platform, where there is one
    /// (recorded in `packages.lock`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub download: BTreeMap<String, GrammarDownload>,
}

/// An archive with a grammar's compiled parser and queries, for one platform.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GrammarDownload {
    /// `https://` URL (or `file://` for local mirrors and tests).
    pub url: String,
    /// Lowercase hex SHA-256 of the archive.
    pub sha256: String,
}

/// Current grammar package layout version.
///
/// Bump it whenever installs start producing something old packages lack,
/// so those packages are reinstalled: `2` added the catalog's extra queries
/// (`folds.scm`, `indents.scm`); `3` records the exact source commits
/// (`url`, `rev`, `queries_rev`) for `packages.lock`.
pub const PACKAGE_FORMAT: u32 = 3;

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde signature")]
const fn is_zero(n: &u32) -> bool {
    *n == 0
}

pub(super) fn valid_ident(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

pub(super) fn validate_manifest(manifest: &GrammarManifest) -> Result<(), String> {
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
