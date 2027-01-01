//! The provider's program that a sidecar runs, such as an AI company's command
//! line tool: the newest one that its maker signed (decision 0058) or, for a
//! maker that doesn't sign, the one the sidecar pins (decision 0084).
//!
//! A sidecar's `ruvi-sidecar.toml` says where the maker publishes it and
//! holds the maker's public key ([`ProgramDecl`]). For a signed one, Ruvi asks for the newest
//! version, checks the signature of its list of files with `gpgv`, and then
//! the executable's SHA-256 against that list. Nothing is installed when any
//! step fails, and Ruvi never runs the program: the plugin finds it at
//! `<data>/plugin-programs/<plugin>/<name>/bin/<executable>`.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;

use semver::Version;
use serde::{Deserialize, Serialize};

use super::download::{check, fetch, make_executable, start_error, verify_sha256};
use super::plugin_manifest::valid_file_name;
use super::plugins::{MANIFEST_FILE, SOURCE_DIR, valid_name};
use super::programs_pinned::{self, Pinned, PinnedFile};
use super::servers::current_platform;
use super::sidecars::{BIN_DIR, SIDECAR_MANIFEST, SIDECARS_DIR, SidecarSpec};
use super::{PackageError, store};
use crate::sandbox::system_command;

/// Directory, next to the plugins directory, that holds every program.
pub const PROGRAMS_DIR: &str = "plugin-programs";
/// Current program package format.
const PROGRAM_FORMAT: u32 = 1;
/// The maker's file with the newest version's number.
const LATEST_FILE: &str = "latest";
/// The maker's list of a version's files.
const LIST_FILE: &str = "manifest.json";
/// The signature of [`LIST_FILE`].
const SIGNATURE_FILE: &str = "manifest.json.sig";
/// Largest [`LATEST_FILE`] and [`LIST_FILE`] read, in bytes.
const MAX_LIST_LEN: u64 = 1024 * 1024;
/// Hex digits of an `OpenPGP` v4 fingerprint.
const FINGERPRINT_LEN: usize = 40;
/// What `gpgv` prints before each line for other programs.
const GPG_STATUS: &str = "[GNUPG:] ";

/// `[program]` of `ruvi-sidecar.toml`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(try_from = "RawDecl")]
pub struct ProgramDecl {
    /// File name of the executable in `bin/`, and at a maker that signs.
    pub executable: String,
    /// Where it comes from, and how Ruvi knows it is the right one.
    pub source: ProgramSource,
}

/// The two ways a `[program]` can be checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProgramSource {
    /// The newest version that its maker signed (decision 0058).
    Signed(Signed),
    /// The one version the sidecar pins (decision 0084).
    Pinned(Pinned),
}

/// A maker that signs what it publishes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signed {
    /// Where the maker publishes it: `<url>/latest`,
    /// `<url>/<version>/manifest.json` and its `.sig`, and
    /// `<url>/<version>/<platform>/<executable>`.
    pub url: String,
    /// The maker's public key: an `OpenPGP` keyring in the sidecar's repository.
    pub key: String,
    /// The fingerprint of that key.
    pub fingerprint: String,
    /// The maker's name for each platform Ruvi knows (`x86_64-linux`).
    pub platforms: BTreeMap<String, String>,
}

/// `[program]` as written: the keys of one of the two forms.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDecl {
    executable: String,
    url: Option<String>,
    key: Option<String>,
    fingerprint: Option<String>,
    platforms: Option<BTreeMap<String, String>>,
    version: Option<String>,
    downloads: Option<BTreeMap<String, PinnedFile>>,
}

impl TryFrom<RawDecl> for ProgramDecl {
    type Error = String;

    fn try_from(raw: RawDecl) -> Result<Self, String> {
        let signed = (raw.url, raw.key, raw.fingerprint, raw.platforms);
        let source = match (signed, raw.version, raw.downloads) {
            ((Some(url), Some(key), Some(fingerprint), Some(platforms)), None, None) => {
                ProgramSource::Signed(Signed {
                    url,
                    key,
                    fingerprint,
                    platforms,
                })
            }
            ((None, None, None, None), Some(version), Some(downloads)) => {
                ProgramSource::Pinned(Pinned { version, downloads })
            }
            _ => {
                return Err(
                    "program needs `url`, `key`, `fingerprint` and `platforms`, \
                            or `version` and `downloads`"
                        .to_owned(),
                );
            }
        };
        Ok(Self {
            executable: raw.executable,
            source,
        })
    }
}

/// The part of `ruvi-sidecar.toml` read here.
#[derive(Deserialize)]
struct ManifestFile {
    program: Option<ProgramDecl>,
}

/// What an installed program records about itself (`installed.toml`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstalledProgram {
    /// Package format.
    pub format: u32,
    /// Plugin whose config lists the sidecar.
    pub plugin: String,
    /// The sidecar's table in that config.
    pub name: String,
    /// Where the maker publishes it.
    pub url: String,
    /// Version number.
    pub version: String,
    /// File name of the executable, in `bin/`.
    pub executable: String,
    /// Lowercase hex SHA-256 of the executable.
    pub sha256: String,
    /// The pinned SHA-256 of the archive it came in, for a pinned one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_sha256: Option<String>,
}

/// The maker's list of a version's files.
#[derive(Deserialize)]
struct FileList {
    version: String,
    platforms: BTreeMap<String, ListedFile>,
}

#[derive(Deserialize)]
struct ListedFile {
    checksum: String,
}

/// What [`install_newest`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Newest {
    /// The installed one is the newest.
    Kept(String),
    /// A new version is installed.
    Installed(InstalledProgram),
}

/// Where programs live, given the plugins directory: its sibling
/// [`PROGRAMS_DIR`].
#[must_use]
pub fn programs_root(plugins_dir: &Path) -> PathBuf {
    plugins_dir.with_file_name(PROGRAMS_DIR)
}

/// Reads the manifest of the program of the sidecar `name` of `plugin`.
#[must_use]
pub fn read_installed(root: &Path, plugin: &str, name: &str) -> Option<InstalledProgram> {
    if !valid_name(plugin) || !valid_name(name) {
        return None;
    }
    let text = std::fs::read_to_string(root.join(plugin).join(name).join(MANIFEST_FILE)).ok()?;
    toml::from_str::<InstalledProgram>(&text)
        .ok()
        .filter(|m| m.plugin == plugin && m.name == name)
}

/// The program that the installed sidecar `spec` declares, if any, and the
/// sidecar's source, which has its key.
///
/// # Errors
/// [`PackageError::Plugin`] when `[program]` is not valid.
pub fn declared(
    plugins_dir: &Path,
    spec: &SidecarSpec,
) -> Result<Option<(ProgramDecl, PathBuf)>, PackageError> {
    let source = plugins_dir
        .with_file_name(SIDECARS_DIR)
        .join(&spec.plugin)
        .join(&spec.name)
        .join(SOURCE_DIR);
    let bad = |message: String| PackageError::Plugin {
        name: spec.label(),
        message: format!("{SIDECAR_MANIFEST}: {message}"),
    };
    // The install of the sidecar checked that it is a small regular file.
    let text =
        std::fs::read_to_string(source.join(SIDECAR_MANIFEST)).map_err(|e| bad(e.to_string()))?;
    let file: ManifestFile = toml::from_str(&text).map_err(|e| bad(e.to_string()))?;
    let Some(decl) = file.program else {
        return Ok(None);
    };
    decl.check().map_err(bad)?;
    Ok(Some((decl, source)))
}

impl ProgramDecl {
    pub(super) fn check(&self) -> Result<(), String> {
        if !valid_file_name(&self.executable) {
            return Err("program.executable is not a file name".to_owned());
        }
        match &self.source {
            ProgramSource::Signed(signed) => signed.check(),
            ProgramSource::Pinned(pinned) => pinned.check(),
        }
    }
}

/// Whether Ruvi downloads from `url`.
pub(super) fn downloads_from(url: &str) -> bool {
    let local = cfg!(test) && url.starts_with("file://");
    local || url.starts_with("https://")
}

impl Signed {
    fn check(&self) -> Result<(), String> {
        if !downloads_from(&self.url) {
            return Err("program.url must start with https://".to_owned());
        }
        let key = Path::new(&self.key);
        if self.key.is_empty() || !key.components().all(|c| matches!(c, Component::Normal(_))) {
            return Err("program.key must be a file of the repository".to_owned());
        }
        if self.fingerprint.len() != FINGERPRINT_LEN
            || !self.fingerprint.chars().all(|c| c.is_ascii_hexdigit())
        {
            return Err(format!(
                "program.fingerprint must be {FINGERPRINT_LEN} hex digits, without spaces"
            ));
        }
        if let Some(name) = self.platforms.values().find(|name| !valid_file_name(name)) {
            return Err(format!("program.platforms: `{name}` is not a file name"));
        }
        Ok(())
    }
}

/// Installs what `decl` asks for, for the sidecar `spec`, into
/// `<root>/<plugin>/<name>`, unless it is there already: the pinned version,
/// or the newest that its maker signed. For a signed one it never goes back to
/// an older version: an old list keeps a good signature.
///
/// # Errors
/// No build for this platform, a failed download, no `gpgv`, a signature that
/// is not the maker's, or a wrong checksum. The installed version, if any, is
/// unchanged then.
pub fn install_newest(
    root: &Path,
    spec: &SidecarSpec,
    decl: &ProgramDecl,
    source: &Path,
) -> Result<Newest, PackageError> {
    let target = Target {
        root,
        spec,
        executable: &decl.executable,
    };
    match &decl.source {
        ProgramSource::Signed(signed) => install_signed(&target, signed, source),
        ProgramSource::Pinned(pinned) => programs_pinned::install(&target, pinned),
    }
}

/// The program of one sidecar, to install.
pub(super) struct Target<'a> {
    root: &'a Path,
    spec: &'a SidecarSpec,
    executable: &'a str,
}

/// An install being put together, away from the installed one.
pub(super) struct Staged {
    plugin_root: PathBuf,
    pub(super) dir: tempfile::TempDir,
}

impl Target<'_> {
    pub(super) fn fail(&self, message: impl std::fmt::Display) -> PackageError {
        PackageError::Install {
            name: self.spec.label(),
            message: format!("{}: {message}", self.executable),
        }
    }

    pub(super) fn installed(&self) -> Option<InstalledProgram> {
        read_installed(self.root, &self.spec.plugin, &self.spec.name)
    }

    pub(super) fn stage(&self) -> Result<Staged, PackageError> {
        let plugin_root = self.root.join(&self.spec.plugin);
        let dir = store::staging_dir(&plugin_root).map_err(|e| self.fail(e.to_string()))?;
        Ok(Staged { plugin_root, dir })
    }

    /// Where the executable goes in `staged`.
    pub(super) fn program_in(&self, staged: &Staged) -> Result<PathBuf, PackageError> {
        let bin = staged.dir.path().join(&self.spec.name).join(BIN_DIR);
        std::fs::create_dir_all(&bin).map_err(|e| self.fail(e.to_string()))?;
        Ok(bin.join(self.executable))
    }

    /// Puts the checked program of `staged` in the place of the installed one.
    pub(super) fn commit(
        &self,
        staged: &Staged,
        installed: InstalledProgram,
    ) -> Result<Newest, PackageError> {
        let io = |e: std::io::Error| self.fail(e.to_string());
        let package = staged.dir.path().join(&self.spec.name);
        make_executable(&package.join(BIN_DIR).join(self.executable)).map_err(io)?;
        let text = toml::to_string(&installed).map_err(|e| self.fail(e.to_string()))?;
        std::fs::write(package.join(MANIFEST_FILE), text).map_err(io)?;
        store::commit(&staged.plugin_root, &self.spec.name, &package).map_err(io)?;
        Ok(Newest::Installed(installed))
    }

    /// What `installed.toml` says of a program with these.
    pub(super) fn record(&self, url: &str, version: &Version, sha256: String) -> InstalledProgram {
        InstalledProgram {
            format: PROGRAM_FORMAT,
            plugin: self.spec.plugin.clone(),
            name: self.spec.name.clone(),
            url: url.to_owned(),
            version: version.to_string(),
            executable: self.executable.to_owned(),
            sha256,
            archive_sha256: None,
        }
    }
}

fn install_signed(
    target: &Target<'_>,
    signed: &Signed,
    source: &Path,
) -> Result<Newest, PackageError> {
    let fail = |message: String| target.fail(message);
    let platform = current_platform();
    let theirs = signed
        .platforms
        .get(&platform)
        .ok_or_else(|| fail(format!("its maker has no build for {platform}")))?;
    let staged = target.stage()?;
    let work = staged.dir.path();
    let latest = newest_version(signed, work).map_err(fail)?;
    if let Some(now) = target.installed()
        && now.url == signed.url
        && Version::parse(&now.version).is_ok_and(|now| now >= latest)
    {
        return Ok(Newest::Kept(now.version));
    }
    let base = format!("{}/{latest}", signed.url);
    let sha256 = signed_checksum(signed, source, &base, &latest, theirs, work).map_err(fail)?;
    let program = target.program_in(&staged)?;
    let url = format!("{base}/{theirs}/{}", target.executable);
    fetch(&url, &program).map_err(fail)?;
    verify_sha256(&program, &sha256).map_err(fail)?;
    target.commit(&staged, target.record(&signed.url, &latest, sha256))
}

/// The number in the maker's [`LATEST_FILE`]. It is not signed; the list it
/// leads to is, and names its own version.
fn newest_version(decl: &Signed, work: &Path) -> Result<Version, String> {
    let file = work.join(LATEST_FILE);
    fetch(&format!("{}/{LATEST_FILE}", decl.url), &file)?;
    let text = read_small(&file)?;
    Version::parse(text.trim()).map_err(|e| format!("the newest version is not a number: {e}"))
}

/// The checksum of this platform's executable in the list of `version`, once
/// the maker's signature of that list is checked.
fn signed_checksum(
    decl: &Signed,
    source: &Path,
    base: &str,
    version: &Version,
    platform: &str,
    work: &Path,
) -> Result<String, String> {
    let (list, signature) = (work.join(LIST_FILE), work.join(SIGNATURE_FILE));
    fetch(&format!("{base}/{LIST_FILE}"), &list)?;
    fetch(&format!("{base}/{SIGNATURE_FILE}"), &signature)?;
    verify_signature(
        &source.join(&decl.key),
        &decl.fingerprint,
        &signature,
        &list,
    )?;
    let files: FileList = serde_json::from_str(&read_small(&list)?)
        .map_err(|e| format!("{LIST_FILE} of {version}: {e}"))?;
    if files.version != version.to_string() {
        return Err(format!(
            "{LIST_FILE} of {version} is the one of {:?}",
            files.version
        ));
    }
    files
        .platforms
        .get(platform)
        .map(|file| file.checksum.to_ascii_lowercase())
        .ok_or_else(|| format!("{version} has no build for {platform}"))
}

fn read_small(file: &Path) -> Result<String, String> {
    let len = std::fs::metadata(file).map_err(|e| e.to_string())?.len();
    if len > MAX_LIST_LEN {
        return Err(format!("a list is larger than {MAX_LIST_LEN} bytes"));
    }
    std::fs::read_to_string(file).map_err(|e| e.to_string())
}

/// Checks with `gpgv` that the key `fingerprint`, from the keyring `key`,
/// signed `file`. `gpgv` reads only that keyring, not the user's keys.
fn verify_signature(
    key: &Path,
    fingerprint: &str,
    signature: &Path,
    file: &Path,
) -> Result<(), String> {
    let program = "gpgv";
    let key = std::fs::canonicalize(key).map_err(|e| format!("the maker's key: {e}"))?;
    let args = [
        OsStr::new("--status-fd"),
        OsStr::new("1"),
        OsStr::new("--keyring"),
        key.as_os_str(),
        OsStr::new("--"),
        signature.as_os_str(),
        file.as_os_str(),
    ];
    let output = system_command(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| start_error(program, &e))?;
    check(program, &output)?;
    if signed_by(&String::from_utf8_lossy(&output.stdout), fingerprint) {
        Ok(())
    } else {
        Err(format!("{LIST_FILE} is not signed by the maker's key"))
    }
}

/// Whether `gpgv`'s status lines have a good signature, by a key that is not
/// expired or revoked, whose primary key is `fingerprint`.
fn signed_by(status: &str, fingerprint: &str) -> bool {
    let lines = || status.lines().filter_map(|l| l.strip_prefix(GPG_STATUS));
    let good = lines().any(|line| line.starts_with("GOODSIG "));
    good && lines()
        .filter_map(|line| line.strip_prefix("VALIDSIG "))
        .filter_map(|line| line.split_whitespace().last())
        .any(|primary| primary.eq_ignore_ascii_case(fingerprint))
}

#[cfg(all(test, unix))]
#[path = "programs_tests.rs"]
mod tests;
