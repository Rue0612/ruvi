//! Prebuilt plugin executables from the plugin's GitHub releases
//! (decision 0014).
//!
//! A plugin whose `ruvi-plugin.toml` has a `[release]` table ships one
//! executable per platform as an asset of each release, plus a
//! [`CHECKSUMS_ASSET`] file listing their SHA-256. Ruvi downloads the asset
//! for this platform and checks it before anything uses it: against the hash
//! in `packages.lock` when the lock has one for this release and platform,
//! otherwise against the release's checksum file, and then records the hash
//! in the lock. Nothing from the plugin is built or run on install.

use std::ffi::OsStr;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::super::PackageError;
use super::super::download::{fetch, make_executable, run_to_file, verify_sha256};
use super::super::lock::LockedPlugin;
use super::super::plugin_manifest::{
    CHECKSUMS_ASSET, MANIFEST_NAME, PluginManifestFile, Release, valid_file_name,
};
use super::super::servers::current_platform;
use super::{PluginSpec, Resolved};

/// Host of the releases Ruvi downloads plugin executables from.
pub const RELEASE_HOST: &str = "github.com";
/// Suffix of a gzip-compressed executable asset.
const GZIP_SUFFIX: &str = ".gz";
/// Length of a SHA-256 checksum in hex.
const SHA256_HEX_LEN: usize = 64;
/// Ways a GitHub repository URL can start, before `<owner>/<repo>`.
const GITHUB_PREFIXES: &[&str] = &[
    "https://github.com/",
    "ssh://git@github.com/",
    "git@github.com:",
];

/// Downloads the release executable into the fetched `source` when its
/// `ruvi-plugin.toml` has a `[release]` table and the entry resolved to a
/// release (a `rev` pin installs the source only). A plugin without the file is
/// installed as is (Ruvi reports the missing file when it loads plugins).
pub(super) fn fetch_binary(
    spec: &PluginSpec,
    resolved: &Resolved,
    locked: Option<&LockedPlugin>,
    release_base: Option<&str>,
    source: &Path,
    work: &Path,
) -> Result<Option<InstalledBinary>, PackageError> {
    if !source.join(MANIFEST_NAME).exists() {
        return Ok(None);
    }
    let file = PluginManifestFile::load(source, &spec.name)?;
    let Some(release) = &file.release else {
        return Ok(None);
    };
    let not_installable = |message: String| PackageError::NotInstallable {
        name: spec.name.clone(),
        message,
    };
    if resolved.tag.is_none() {
        // A `rev` pin has no release: it is how a plugin's developer tries an
        // unreleased commit, building it in the installed source themselves.
        return Ok(None);
    }
    let base = release_base.ok_or_else(|| {
        not_installable(format!(
            "the plugin ships prebuilt executables, which Ruvi downloads from {} releases; \
             `{}` is not a {} repository",
            RELEASE_HOST, spec.url, RELEASE_HOST
        ))
    })?;
    let platform = current_platform();
    let locked_sha256 = locked
        .filter(|l| l.url == spec.url && l.rev.eq_ignore_ascii_case(&resolved.rev))
        .and_then(|l| l.binaries.get(&platform))
        .map(String::as_str);
    BinaryInstall {
        name: &spec.name,
        release,
        program: file.run.command.first().map_or("", String::as_str),
        base,
        platform: &platform,
        locked_sha256,
    }
    .run(source, work)
    .map(Some)
}

/// A release tag and the commit it points at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseTag {
    /// Full commit hash.
    pub rev: String,
    /// Tag name as in the repository (`v1.2.3` or `1.2.3`).
    pub tag: String,
}

/// The executable installed from a release, recorded in `installed.toml`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct InstalledBinary {
    /// Platform it was built for (`x86_64-linux`).
    pub platform: String,
    /// Release asset it came from.
    pub asset: String,
    /// Lowercase hex SHA-256 of the downloaded asset.
    pub sha256: String,
}

/// Where the files of release `tag` of the GitHub repository `url` are
/// downloaded from (`<base>/<asset>`), or `None` when `url` is not a GitHub
/// repository.
#[must_use]
pub fn github_release_base(url: &str, tag: &str) -> Option<String> {
    let rest = GITHUB_PREFIXES.iter().find_map(|p| url.strip_prefix(p))?;
    let rest = rest.trim_end_matches('/');
    let rest = rest.strip_suffix(".git").unwrap_or(rest);
    let (owner, repo) = rest.split_once('/')?;
    let plain = |s: &str| valid_file_name(s) && s != "..";
    if !plain(owner) || !plain(repo) || !plain(tag) {
        return None;
    }
    Some(format!(
        "https://{RELEASE_HOST}/{owner}/{repo}/releases/download/{tag}"
    ))
}

/// What [`BinaryInstall::run`] needs to know about one plugin install.
pub(in crate::packages) struct BinaryInstall<'a> {
    /// Plugin name, for errors.
    pub name: &'a str,
    /// The plugin's `[release]` table.
    pub release: &'a Release,
    /// `run.command`'s program: where the executable goes, inside `source`.
    pub program: &'a str,
    /// Release download base (see [`github_release_base`]).
    pub base: &'a str,
    /// This platform ([`super::super::servers::current_platform`]).
    pub platform: &'a str,
    /// Hash in `packages.lock` for this release and platform, if any.
    pub locked_sha256: Option<&'a str>,
}

impl BinaryInstall<'_> {
    /// Downloads, checks and places the executable for this platform at
    /// `<source>/<program>`, using `work` for the downloads.
    ///
    /// # Errors
    /// No asset for this platform, a path already taken by the repository,
    /// a failed download, a missing or wrong checksum.
    pub(in crate::packages) fn run(
        &self,
        source: &Path,
        work: &Path,
    ) -> Result<InstalledBinary, PackageError> {
        let fail = |message: String| PackageError::Install {
            name: self.name.to_owned(),
            message,
        };
        let asset =
            self.release
                .assets
                .get(self.platform)
                .ok_or_else(|| PackageError::NotInstallable {
                    name: self.name.to_owned(),
                    message: format!(
                        "the plugin publishes no build for {} (it has: {})",
                        self.platform,
                        self.release
                            .assets
                            .keys()
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                })?;
        let dest = source.join(self.program);
        if has_symlink_parent(source, self.program) {
            return Err(fail(format!(
                "a directory on the way to `{}` is a symbolic link in the repository",
                self.program
            )));
        }
        if dest.symlink_metadata().is_ok() {
            return Err(fail(format!(
                "`{}` is a file of the repository; the release executable needs that path free",
                self.program
            )));
        }
        let expected = match self.locked_sha256 {
            Some(sha) => sha.to_owned(),
            None => self.published_sha256(asset, work).map_err(fail)?,
        };
        let file = work.join(asset);
        fetch(&format!("{}/{asset}", self.base), &file).map_err(fail)?;
        verify_sha256(&file, &expected).map_err(|e| {
            fail(if self.locked_sha256.is_some() {
                format!(
                    "{e} (the hash in packages.lock); the release asset changed since it was locked"
                )
            } else {
                e
            })
        })?;
        place(&file, asset, &dest).map_err(fail)?;
        Ok(InstalledBinary {
            platform: self.platform.to_owned(),
            asset: asset.clone(),
            sha256: expected.to_ascii_lowercase(),
        })
    }

    /// The SHA-256 the release's checksum file gives for `asset`.
    fn published_sha256(&self, asset: &str, work: &Path) -> Result<String, String> {
        let file = work.join(CHECKSUMS_ASSET);
        fetch(&format!("{}/{CHECKSUMS_ASSET}", self.base), &file)?;
        let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
        checksum_for(&text, asset).ok_or_else(|| {
            format!("{CHECKSUMS_ASSET} of the release has no checksum for `{asset}`")
        })
    }
}

/// The hash of `asset` in a `sha256sum` listing (`<hex>  <name>` or, in
/// binary mode, `<hex> *<name>`).
fn checksum_for(listing: &str, asset: &str) -> Option<String> {
    listing.lines().find_map(|line| {
        let (hash, name) = line.trim_end().split_once(' ')?;
        let name = name.trim_start_matches([' ', '*']);
        (name == asset
            && hash.len() == SHA256_HEX_LEN
            && hash.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| hash.to_ascii_lowercase())
    })
}

/// Whether a directory between `source` and `<source>/<program>` is a
/// symbolic link, which would let the executable land outside the plugin.
fn has_symlink_parent(source: &Path, program: &str) -> bool {
    let mut dir = source.to_path_buf();
    let Some(parent) = Path::new(program).parent() else {
        return false;
    };
    parent.components().any(|c| {
        dir.push(c);
        dir.symlink_metadata()
            .is_ok_and(|m| m.file_type().is_symlink())
    })
}

/// Puts the downloaded `file` at `dest`: unpacked when the asset is
/// gzip-compressed, as is otherwise; then makes it executable.
fn place(file: &Path, asset: &str, dest: &Path) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if asset.ends_with(GZIP_SUFFIX) {
        run_to_file("gzip", &[OsStr::new("-dc"), file.as_os_str()], dest)?;
    } else {
        std::fs::copy(file, dest).map_err(|e| e.to_string())?;
    }
    make_executable(dest).map_err(|e| e.to_string())
}
