//! Grammars that come already compiled (decision 0083).
//!
//! `ruvi-grammars` builds and publishes one archive per grammar and platform,
//! with the compiled parser and its queries. `prebuilt.toml`, inside Ruvi,
//! holds each archive's SHA-256, so a parser that wasn't reviewed with Ruvi's
//! own code is never opened. A wrong hash is an error: Ruvi doesn't compile
//! instead, because somebody may have changed the file.

use std::env::consts::DLL_EXTENSION;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::download::{check, fetch, start_error, verify_sha256};
use super::licenses::{self, LICENSES_DIR};
use super::limits::{self, PACKAGE_LIMITS};
use super::lock::{LockedGrammar, Lockfile};
use super::{Catalog, GrammarSpec, PackageError};
use crate::treesitter::{GrammarDownload, copy_dir};

/// Directory of the compiled parser in a package.
const LIB_DIR: &str = "lib";
/// Directory of the queries in a package.
const QUERIES_DIR: &str = "queries";
/// The queries that every grammar needs for its colors.
const HIGHLIGHTS: &str = "queries/highlights.scm";
/// Makes `tar` write the same bytes for the same files.
const SAME_BYTES: [&str; 6] = [
    "--sort=name",
    "--mtime=@0",
    "--owner=0",
    "--group=0",
    "--numeric-owner",
    "--mode=u=rwX,go=rX",
];

/// The compiled packages this Ruvi knows (`prebuilt.toml`).
#[must_use]
pub fn builtin() -> Vec<LockedGrammar> {
    toml::from_str::<Lockfile>(include_str!("prebuilt.toml"))
        .unwrap_or_default()
        .grammars
}

/// The compiled packages of exactly what `spec` asks for: the ones in the
/// user's lock, or else the ones that `catalog` knows for the same commits.
pub(super) fn find(
    catalog: &Catalog,
    spec: &GrammarSpec,
    locked: Option<&LockedGrammar>,
) -> Option<LockedGrammar> {
    if let Some(locked) = locked.filter(|l| !l.download.is_empty()) {
        return Some(locked.clone());
    }
    let same_queries = |known: &LockedGrammar| match (locked, &known.queries_rev) {
        (Some(locked), rev) => locked.queries_rev == *rev,
        (None, Some(rev)) => catalog.query_source().is_some_and(|q| q.git.rev == *rev),
        (None, None) => true,
    };
    catalog
        .prebuilt
        .iter()
        .find(|p| p.name == spec.name && p.url == spec.git.url && p.rev == spec.git.rev)
        .filter(|p| same_queries(p))
        .cloned()
}

/// Downloads the compiled package of `spec` and unpacks it to
/// `<staging>/<name>`, once its hash is right.
pub(super) fn install(
    spec: &GrammarSpec,
    download: &GrammarDownload,
    staging: &Path,
) -> Result<PathBuf, PackageError> {
    let fail = |message: String| PackageError::Install {
        name: spec.name.clone(),
        message: format!("{}: {message}", download.url),
    };
    let io = |e: std::io::Error| fail(e.to_string());
    let work = tempfile::Builder::new()
        .prefix(".fetch-")
        .tempdir_in(staging)
        .map_err(io)?;
    let archive = work.path().join("package.tar.gz");
    fetch(&download.url, &archive).map_err(fail)?;
    verify_sha256(&archive, &download.sha256).map_err(fail)?;

    let files = work.path().join("files");
    std::fs::create_dir(&files).map_err(io)?;
    let args = [
        OsStr::new("-xzf"),
        archive.as_os_str(),
        OsStr::new("-C"),
        files.as_os_str(),
    ];
    limits::unpack("tar", &args, &files, &PACKAGE_LIMITS).map_err(fail)?;

    let symbol = spec
        .symbol
        .clone()
        .unwrap_or_else(|| spec.name.replace('-', "_"));
    let parser = Path::new(LIB_DIR)
        .join(symbol)
        .with_extension(DLL_EXTENSION);
    let is_file = std::fs::symlink_metadata(files.join(&parser)).is_ok_and(|m| m.is_file());
    if !is_file {
        return Err(fail(format!("it has no {}", parser.display())));
    }
    // Only what a package needs, and no links: `copy_dir` skips them.
    let package = staging.join(&spec.name);
    std::fs::create_dir_all(package.join(LIB_DIR)).map_err(io)?;
    std::fs::copy(files.join(&parser), package.join(&parser)).map_err(io)?;
    for dir in [QUERIES_DIR, LICENSES_DIR] {
        let from = files.join(dir);
        if std::fs::symlink_metadata(&from).is_ok_and(|m| m.is_dir()) {
            copy_dir(&from, &package.join(dir)).map_err(io)?;
        }
    }
    Ok(package)
}

/// Writes the installed grammar package `package` to `archive`. The same
/// files always give the same bytes. Needs GNU tar.
///
/// # Errors
/// Fails when the package has no highlights, which means that the catalog
/// looks for them in the wrong folder, when it lacks the license of one of `repositories`, the
/// addresses it was made from, or when `tar` can't write the archive.
pub fn pack(package: &Path, repositories: &[&str], archive: &Path) -> Result<(), String> {
    if let Some(url) = repositories.iter().find(|url| !licenses::has(package, url)) {
        return Err(format!("{url} has no license file"));
    }
    if !package.join(HIGHLIGHTS).is_file() {
        return Err(format!("the package has no {HIGHLIGHTS}"));
    }
    let program = "tar";
    let mut command = Command::new(program);
    command
        .args(SAME_BYTES)
        // Without a name or a time in the header.
        .args(["-I", "gzip -9n", "-cf"])
        .arg(archive)
        .arg("-C")
        .arg(package)
        .arg("--")
        .args([LIB_DIR, LICENSES_DIR, QUERIES_DIR]);
    let output = command.output().map_err(|e| start_error(program, &e))?;
    check(program, &output)
}

#[cfg(all(test, target_os = "linux"))]
#[path = "prebuilt_tests.rs"]
mod tests;
