//! A program whose maker doesn't sign it (decision 0084): the sidecar pins one
//! version and the SHA-256 of each platform's archive.

use std::collections::BTreeMap;
use std::ffi::OsStr;

use semver::Version;
use serde::Deserialize;

use super::PackageError;
use super::download::{fetch, run_to_file, sha256_file, verify_sha256};
use super::plugin_manifest::valid_file_name;
use super::programs::{Newest, Target, downloads_from};
use super::servers::current_platform;

/// How an archive's address ends. The only kind that is unpacked.
const ARCHIVE_SUFFIX: &str = ".tar.gz";
/// The downloaded archive, while it is checked.
const ARCHIVE_FILE: &str = "archive.tar.gz";
/// Hex digits of a SHA-256.
const SHA256_LEN: usize = 64;

/// The one version a sidecar pins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pinned {
    /// Version number.
    pub version: String,
    /// The archive of each platform Ruvi knows (`x86_64-linux`).
    pub downloads: BTreeMap<String, PinnedFile>,
}

/// One platform's archive.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PinnedFile {
    /// Where it is.
    pub url: String,
    /// Its SHA-256, in hex.
    pub sha256: String,
    /// The name of the executable in it.
    pub member: String,
}

impl Pinned {
    pub(super) fn check(&self) -> Result<(), String> {
        Version::parse(&self.version)
            .map_err(|e| format!("program.version is not a version number: {e}"))?;
        for file in self.downloads.values() {
            if !downloads_from(&file.url) || !file.url.ends_with(ARCHIVE_SUFFIX) {
                return Err(format!(
                    "program.downloads: `url` must be an https:// {ARCHIVE_SUFFIX}"
                ));
            }
            if file.sha256.len() != SHA256_LEN
                || !file.sha256.chars().all(|c| c.is_ascii_hexdigit())
            {
                return Err(format!(
                    "program.downloads: `sha256` must be {SHA256_LEN} hex digits"
                ));
            }
            // It is an argument of `tar`.
            if !valid_file_name(&file.member) || file.member.starts_with('-') {
                return Err("program.downloads: `member` is not a file name".to_owned());
            }
        }
        Ok(())
    }
}

/// Installs the pinned version, older or newer than the installed one: the
/// sidecar's release decides.
pub(super) fn install(target: &Target<'_>, pinned: &Pinned) -> Result<Newest, PackageError> {
    let fail = |message: String| target.fail(message);
    let platform = current_platform();
    let file = pinned
        .downloads
        .get(&platform)
        .ok_or_else(|| fail(format!("there is no build for {platform}")))?;
    let version = Version::parse(&pinned.version).map_err(|e| fail(e.to_string()))?;
    let archive_sha256 = file.sha256.to_ascii_lowercase();
    if let Some(now) = target.installed()
        && now.url == file.url
        && now.version == version.to_string()
        && now.archive_sha256.as_ref() == Some(&archive_sha256)
    {
        return Ok(Newest::Kept(now.version));
    }
    let staged = target.stage()?;
    let archive = staged.dir.path().join(ARCHIVE_FILE);
    fetch(&file.url, &archive).map_err(fail)?;
    verify_sha256(&archive, &archive_sha256).map_err(fail)?;
    let program = target.program_in(&staged)?;
    // To standard output: nothing else of the archive is written, and what
    // comes out is a plain file of a limited size.
    let args = [
        OsStr::new("-xzOf"),
        archive.as_os_str(),
        OsStr::new("--"),
        OsStr::new(&file.member),
    ];
    run_to_file("tar", &args, &program).map_err(fail)?;
    if std::fs::metadata(&program)
        .map_err(|e| fail(e.to_string()))?
        .len()
        == 0
    {
        return Err(fail(format!("`{}` in the archive is empty", file.member)));
    }
    let sha256 = sha256_file(&program).map_err(|e| fail(e.to_string()))?;
    let mut installed = target.record(&file.url, &version, sha256);
    installed.archive_sha256 = Some(archive_sha256);
    target.commit(&staged, installed)
}

#[cfg(all(test, unix))]
#[path = "programs_pinned_tests.rs"]
mod tests;
