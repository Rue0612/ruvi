//! Package manager bridge types for the external plugin protocol.

use serde::{Deserialize, Serialize};

/// Package kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PackageKind {
    /// Tree-sitter grammar.
    Grammar,
    /// Language server.
    Server,
    /// External plugin.
    Plugin,
}

/// One row of `packages/list`, like a row of `:Packages`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageInfo {
    /// Kind.
    pub kind: PackageKind,
    /// Name.
    pub name: String,
    /// Status as `:Packages` words it (`installed`, `update available`,
    /// `not installed`, `found in PATH`, `no build for this platform`,
    /// `not in config`, `not in catalog`).
    pub status: String,
    /// Installed version or commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed: Option<String>,
    /// Version the catalog or `config.toml` wants.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wanted: Option<String>,
}

/// `packages/list` result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackagesListResult {
    /// Every package Ruvi knows.
    pub packages: Vec<PackageInfo>,
}

/// What `packages/run` does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PackageOp {
    /// Install the locked or catalog version.
    Install,
    /// Move to the newest allowed version.
    Update,
    /// Remove.
    Remove,
    /// Go back to the previous version.
    Rollback,
}

/// `packages/run` parameters. Runs in the background; the result arrives
/// when the job ends. Ruvi asks the user to confirm `remove` of anything and
/// every operation on a plugin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackagesRunParams {
    /// Operation.
    pub op: PackageOp,
    /// Kind.
    pub kind: PackageKind,
    /// Package names.
    pub names: Vec<String>,
}

/// Outcome of one package in `packages/run`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageChange {
    /// Name.
    pub name: String,
    /// `true` when it worked.
    pub ok: bool,
    /// What happened (`installed 1.2.0`, or the error).
    pub message: String,
}

/// `packages/run` result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackagesRunResult {
    /// One entry per name.
    pub changes: Vec<PackageChange>,
}
