//! The provider's program that a sidecar runs (decision 0058), such as an AI
//! company's command line tool: always the newest one that its maker signed.
//!
//! A sidecar's `ruvi-sidecar.toml` says where the maker publishes it and
//! holds the maker's public key ([`ProgramDecl`]). Ruvi asks for the newest
//! version, checks the signature of its list of files with `gpgv`, and then
//! the executable's SHA-256 against that list. Nothing is installed when any
//! step fails, and Ruvi never runs the program: the plugin finds it at
//! `<data>/plugin-programs/<plugin>/<name>/bin/<executable>`.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use semver::Version;
use serde::{Deserialize, Serialize};

use super::download::{check, fetch, make_executable, start_error, verify_sha256};
use super::plugin_manifest::valid_file_name;
use super::plugins::{MANIFEST_FILE, SOURCE_DIR, valid_name};
use super::servers::current_platform;
use super::sidecars::{BIN_DIR, SIDECAR_MANIFEST, SIDECARS_DIR, SidecarSpec};
use super::{PackageError, store};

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
#[serde(deny_unknown_fields)]
pub struct ProgramDecl {
    /// File name of the executable, at the maker and in `bin/`.
    pub executable: String,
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

/// Where an installed program's executable lives on disk.
#[must_use]
pub fn executable_path(root: &Path, plugin: &str, name: &str, executable: &str) -> PathBuf {
    root.join(plugin).join(name).join(BIN_DIR).join(executable)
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
    fn check(&self) -> Result<(), String> {
        if !valid_file_name(&self.executable) {
            return Err("program.executable is not a file name".to_owned());
        }
        let local = cfg!(test) && self.url.starts_with("file://");
        if !local && !self.url.starts_with("https://") {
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

/// Installs the newest version of `decl` for the sidecar `spec` into
/// `<root>/<plugin>/<name>`, unless it is there already. It never goes back
/// to an older version: an old list keeps a good signature.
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
    let fail = |message: String| PackageError::Install {
        name: spec.label(),
        message: format!("{}: {message}", decl.executable),
    };
    let io = |e: std::io::Error| fail(e.to_string());
    let platform = current_platform();
    let theirs = decl
        .platforms
        .get(&platform)
        .ok_or_else(|| fail(format!("its maker has no build for {platform}")))?;
    let plugin_root = root.join(&spec.plugin);
    let staging = store::staging_dir(&plugin_root).map_err(io)?;
    let work = staging.path();
    let latest = newest_version(decl, work).map_err(fail)?;
    if let Some(now) = read_installed(root, &spec.plugin, &spec.name)
        && now.url == decl.url
        && now.executable == decl.executable
        && executable_path(root, &spec.plugin, &spec.name, &decl.executable).is_file()
        && Version::parse(&now.version).is_ok_and(|now| now >= latest)
    {
        return Ok(Newest::Kept(now.version));
    }
    let base = format!("{}/{latest}", decl.url);
    let sha256 = signed_checksum(decl, source, &base, &latest, theirs, work).map_err(fail)?;
    let package = work.join(&spec.name);
    let bin = package.join(BIN_DIR);
    std::fs::create_dir_all(&bin).map_err(io)?;
    let program = bin.join(&decl.executable);
    fetch(&format!("{base}/{theirs}/{}", decl.executable), &program).map_err(fail)?;
    verify_sha256(&program, &sha256).map_err(fail)?;
    make_executable(&program).map_err(io)?;
    let installed = InstalledProgram {
        format: PROGRAM_FORMAT,
        plugin: spec.plugin.clone(),
        name: spec.name.clone(),
        url: decl.url.clone(),
        version: latest.to_string(),
        executable: decl.executable.clone(),
        sha256,
    };
    let text = toml::to_string(&installed).map_err(|e| fail(e.to_string()))?;
    std::fs::write(package.join(MANIFEST_FILE), text).map_err(io)?;
    store::commit(&plugin_root, &spec.name, &package).map_err(io)?;
    Ok(Newest::Installed(installed))
}

/// The number in the maker's [`LATEST_FILE`]. It is not signed; the list it
/// leads to is, and names its own version.
fn newest_version(decl: &ProgramDecl, work: &Path) -> Result<Version, String> {
    let file = work.join(LATEST_FILE);
    fetch(&format!("{}/{LATEST_FILE}", decl.url), &file)?;
    let text = read_small(&file)?;
    Version::parse(text.trim()).map_err(|e| format!("the newest version is not a number: {e}"))
}

/// The checksum of this platform's executable in the list of `version`, once
/// the maker's signature of that list is checked.
fn signed_checksum(
    decl: &ProgramDecl,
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
    let output = Command::new(program)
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
