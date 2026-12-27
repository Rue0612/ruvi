//! Downloading the files of a plugin's service and putting them in place.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::Path;

use super::super::download::sha256_file;
use super::super::lock::LockedPlugin;
use super::super::plugin_manifest::PluginManifestFile;
use super::super::plugins::release::{BinaryInstall, github_release_base, not_on_release_host};
use super::super::plugins::{InstalledBinary, PluginSpec, Resolved, SOURCE_DIR, short_rev};
use super::super::servers::current_platform;
use super::super::{PackageError, store};
use super::{
    InstalledService, ServiceDecl, as_release, check_directory, delete_directories, is_missing,
    is_regular_file, recorded, service_dir,
};

/// Directory, inside the staging one, where the checked files wait.
const STAGED_FILES: &str = "files";
/// Directory, inside the staging one, for the downloads.
const DOWNLOADS: &str = "downloads";
/// How the name of a staging directory starts ([`store::staging_dir`]).
const STAGING_PREFIX: &[u8] = b".staging-";

/// Installs the service that `file` declares, for the release `resolved` of
/// `spec`. `None` without one, or for a `rev` pin: its developer builds it.
///
/// Every file is downloaded and checked before any goes in place, so a
/// failure changes nothing.
pub(in crate::packages) fn install(
    plugins_dir: &Path,
    spec: &PluginSpec,
    file: &PluginManifestFile,
    resolved: &Resolved,
    locked: Option<&LockedPlugin>,
    release_base: Option<&str>,
) -> Result<Option<InstalledService>, PackageError> {
    let (Some(decl), Some(version), Some(tag)) = (&file.service, &resolved.version, &resolved.tag)
    else {
        return Ok(None);
    };
    let platform = current_platform();
    let hashes = locked
        .filter(|l| l.url == spec.url && l.rev.eq_ignore_ascii_case(&resolved.rev))
        .into_iter()
        .flat_map(|l| &l.service)
        .filter_map(|(file, hashes)| Some((file.clone(), hashes.get(&platform)?.clone())))
        .collect();
    let version = format!("{version}-{}", short_rev(&resolved.rev));
    let files = Download {
        plugin: &spec.name,
        decl,
        base: release_base.ok_or_else(|| not_on_release_host(&spec.name, &spec.url))?,
        platform: &platform,
        hashes,
    }
    .run(plugins_dir, &version)?;
    Ok(Some(InstalledService {
        version,
        tag: tag.clone(),
        files,
    }))
}

/// Puts back the files that the plugin in `package` recorded and are gone,
/// with the hashes it recorded. The others are not touched.
pub(in crate::packages) fn restore(
    plugins_dir: &Path,
    package: &Path,
    plugin: &str,
) -> Result<(), PackageError> {
    let base = recorded(package, plugin)
        .and_then(|record| github_release_base(&record.url, &record.service?.tag));
    restore_from(plugins_dir, package, plugin, base.as_deref())
}

/// [`restore`] with the release download base given (tests use a local
/// directory).
pub(super) fn restore_from(
    plugins_dir: &Path,
    package: &Path,
    plugin: &str,
    release_base: Option<&str>,
) -> Result<(), PackageError> {
    let file = PluginManifestFile::load(&package.join(SOURCE_DIR), plugin)?;
    let Some(record) = recorded(package, plugin) else {
        return Ok(());
    };
    let (Some(decl), Some(service)) = (&file.service, record.service) else {
        return Ok(());
    };
    let platform = current_platform();
    Download {
        plugin,
        decl,
        base: release_base.ok_or_else(|| not_on_release_host(plugin, &record.url))?,
        platform: &platform,
        hashes: service
            .files
            .into_iter()
            .filter(|(_, binary)| binary.platform == platform)
            .map(|(file, binary)| (file, binary.sha256))
            .collect(),
    }
    .run(plugins_dir, &service.version)
    .map(|_| ())
}

/// The files of one version of a service, to download.
struct Download<'a> {
    plugin: &'a str,
    decl: &'a ServiceDecl,
    /// Release download base ([`github_release_base`]).
    base: &'a str,
    platform: &'a str,
    /// Hashes already known for this release and platform, by file.
    hashes: BTreeMap<String, String>,
}

impl Download<'_> {
    /// Downloads and checks every file, then puts them in the directory of
    /// `version`.
    fn run(
        &self,
        plugins_dir: &Path,
        version: &str,
    ) -> Result<BTreeMap<String, InstalledBinary>, PackageError> {
        let fail = |message: String| PackageError::Install {
            name: self.plugin.to_owned(),
            message,
        };
        let io = |e: std::io::Error| fail(e.to_string());
        let root = service_dir(plugins_dir, self.plugin);
        delete_directories(&root, is_staging).map_err(io)?;
        let staging = store::staging_dir(&root).map_err(io)?;
        let staged = staging.path().join(STAGED_FILES);
        let downloads = staging.path().join(DOWNLOADS);
        for dir in [&staged, &downloads] {
            std::fs::create_dir(dir).map_err(io)?;
        }
        let mut files = BTreeMap::new();
        for (file, assets) in &self.decl.files {
            let binary = BinaryInstall {
                name: self.plugin,
                release: &as_release(assets),
                program: file,
                base: self.base,
                platform: self.platform,
                locked_sha256: self.hashes.get(file).map(String::as_str),
            }
            .run(&staged, &downloads)
            .map_err(|e| about_file(e, file))?;
            files.insert(file.clone(), binary);
        }
        place(&staged, &root.join(version), &files).map_err(fail)?;
        Ok(files)
    }
}

fn is_staging(name: &OsStr) -> bool {
    name.as_encoded_bytes().starts_with(STAGING_PREFIX)
}

/// Moves the `staged` files to `dir`. When the version is already there it
/// may be running, so only the files that are missing go in, and one with
/// other content is an error.
fn place(
    staged: &Path,
    dir: &Path,
    files: &BTreeMap<String, InstalledBinary>,
) -> Result<(), String> {
    if is_missing(dir) {
        return std::fs::rename(staged, dir).map_err(|e| e.to_string());
    }
    check_directory(dir)?;
    let missing: Vec<&String> = files.keys().filter(|f| is_missing(&dir.join(f))).collect();
    for file in files.keys().filter(|f| !missing.contains(f)) {
        let (new, old) = (staged.join(file), dir.join(file));
        let hash = |path: &Path| sha256_file(path).map_err(|e| e.to_string());
        if !is_regular_file(&old) || hash(&new)? != hash(&old)? {
            return Err(format!(
                "{} is already there with other content, and may be running; \
                 remove the plugin and install it again",
                old.display()
            ));
        }
    }
    for file in missing {
        std::fs::rename(staged.join(file), dir.join(file)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Says which of the service's files an error is about.
fn about_file(error: PackageError, file: &str) -> PackageError {
    let about = |message: String| format!("service file `{file}`: {message}");
    match error {
        PackageError::Install { name, message } => PackageError::Install {
            name,
            message: about(message),
        },
        PackageError::NotInstallable { name, message } => PackageError::NotInstallable {
            name,
            message: about(message),
        },
        other => other,
    }
}
