//! Language server packages: Ruvi's built-in, Mason-like server installer.
//!
//! The catalog (`servers.toml`, plus the user's
//! `$XDG_CONFIG_HOME/ruvi/servers.toml`) pins each server to one version:
//! prebuilt release archives per platform with a SHA-256 checksum, or a crate
//! built with `cargo install --locked`. Ruvi never uses npm or a system package
//! manager: a server with neither source is not installed by Ruvi, which tells
//! the user how to install it and uses it from `$PATH` once it is there.
//! Installed servers live in `$XDG_DATA_HOME/ruvi/servers/<name>/`
//! next to the grammar packages, each with a `server.toml` manifest naming
//! its executable.
//!
//! Like grammar fetching, everything runs through [`std::process::Command`]
//! without a shell, using tools a developer machine already has: `curl` to
//! download (HTTPS only), `gzip` / `tar` / `unzip` to unpack, `cargo` for
//! crates. Checksums are verified before anything is unpacked.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::PackageError;

/// File name of the manifest inside an installed server package.
pub const SERVER_MANIFEST: &str = "server.toml";

/// How a downloaded file is unpacked.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Archive {
    /// A single gzip-compressed executable, unpacked to `bin`.
    #[serde(rename = "gz")]
    Gz,
    /// A gzip-compressed tarball.
    #[serde(rename = "tar.gz")]
    TarGz,
    /// A zip archive.
    #[serde(rename = "zip")]
    Zip,
    /// The download is the executable itself.
    #[default]
    #[serde(rename = "binary")]
    Binary,
}

/// A prebuilt release for one platform.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Download {
    /// `https://` URL (or `file://` for local mirrors and tests).
    pub url: String,
    /// Lowercase hex SHA-256 of the downloaded file.
    pub sha256: String,
    /// How to unpack it.
    #[serde(default)]
    pub archive: Archive,
    /// Path of the executable inside the unpacked package.
    pub bin: String,
}

/// A server distributed as a crate on crates.io, built with
/// `cargo install --locked` (needs `cargo`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CargoSource {
    /// Crate name, e.g. `taplo-cli`.
    #[serde(rename = "crate")]
    pub name: String,
    /// Exact version.
    pub version: String,
    /// Cargo features to enable (e.g. `lsp` for `taplo-cli`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
}

/// Catalog entry for a language server.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ServerSpec {
    /// Server name, nvim-lspconfig style (`rust_analyzer`, `lua_ls`, ...).
    pub name: String,
    /// Filetypes (grammar names) the server handles.
    #[serde(default)]
    pub languages: Vec<String>,
    /// Program and arguments; the program is looked up in the installed
    /// package first, then in `$PATH`.
    pub command: Vec<String>,
    /// Files or directories that mark the workspace root.
    #[serde(default)]
    pub root_markers: Vec<String>,
    /// Pinned upstream version (informational, shown by `--list-servers`).
    pub version: String,
    /// Prebuilt releases keyed by platform (see [`current_platform`]).
    #[serde(default)]
    pub download: BTreeMap<String, Download>,
    /// Crate built with `cargo install --locked`, used when there is no
    /// download for this platform.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cargo: Option<CargoSource>,
    /// System package names by package manager (`pacman`, `brew`, `winget`,
    /// ...), shown to the user when Ruvi cannot install the server. Ruvi
    /// never runs these itself.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub system: BTreeMap<String, String>,
    /// Sent as `initializationOptions` (e.g. jsonls `provideFormatter`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub init_options: Option<toml::Table>,
    /// Served to `workspace/configuration` (e.g. `[server.settings.Lua]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<toml::Table>,
}

impl ServerSpec {
    /// The program name from [`ServerSpec::command`].
    #[must_use]
    pub fn program(&self) -> &str {
        self.command.first().map_or("", String::as_str)
    }

    /// Arguments from [`ServerSpec::command`].
    #[must_use]
    pub fn args(&self) -> &[String] {
        self.command.get(1..).unwrap_or_default()
    }

    /// Whether Ruvi can install this server on `platform`.
    #[must_use]
    pub fn installable_on(&self, platform: &str) -> bool {
        self.download.contains_key(platform) || self.cargo.is_some()
    }

    /// What to tell the user when Ruvi cannot install this server: the
    /// commands for the package managers found in `$PATH` (all known ones
    /// when none is found).
    #[must_use]
    pub fn missing_message(&self) -> String {
        let name = &self.name;
        let program = self.program();
        let known: Vec<(&str, String)> = self
            .system
            .iter()
            .filter_map(|(manager, package)| {
                system_install_command(manager, package).map(|cmd| (manager.as_str(), cmd))
            })
            .collect();
        let present: Vec<&(&str, String)> = known
            .iter()
            .filter(|(manager, _)| find_program(manager, &[]).is_some())
            .collect();
        let shown: Vec<&(&str, String)> = if present.is_empty() {
            known.iter().collect()
        } else {
            present
        };
        let how = if shown.is_empty() {
            format!("install `{program}` with your system package manager")
        } else {
            let cmds: Vec<String> = shown.iter().map(|(_, c)| format!("`{c}`")).collect();
            format!(
                "install it with your system package manager: {}",
                cmds.join(" or ")
            )
        };
        format!(
            "language server `{name}` is not installed and Ruvi cannot install it \
             (no prebuilt release or crate for this platform); {how}. \
             Ruvi uses `{program}` automatically once it is in $PATH"
        )
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ServerCatalogFile {
    #[serde(default)]
    server: Vec<ServerSpec>,
}

/// The set of language servers Ruvi knows how to install and start.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ServerCatalog {
    servers: BTreeMap<String, ServerSpec>,
}

fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The command line that installs `package` with `manager`, for the message
/// shown to the user. Unknown managers are not shown.
fn system_install_command(manager: &str, package: &str) -> Option<String> {
    let cmd = match manager {
        "pacman" => format!("sudo pacman -S {package}"),
        "brew" => format!("brew install {package}"),
        "winget" => format!("winget install {package}"),
        "apt" => format!("sudo apt install {package}"),
        "dnf" => format!("sudo dnf install {package}"),
        "zypper" => format!("sudo zypper install {package}"),
        "apk" => format!("sudo apk add {package}"),
        "scoop" => format!("scoop install {package}"),
        "choco" => format!("choco install {package}"),
        "nix" => format!("nix profile install nixpkgs#{package}"),
        _ => return None,
    };
    Some(cmd)
}

/// A relative path that stays inside its base directory.
fn contained(rel: &str) -> bool {
    let path = Path::new(rel);
    !rel.is_empty()
        && path
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

impl ServerSpec {
    /// Checks names, checksums, paths, URLs and crate coordinates.
    ///
    /// Run on catalog entries and again on a spec rebuilt from a lockfile,
    /// because the lockfile travels with dotfiles and is not trusted more
    /// than a catalog.
    fn validate(&self) -> Result<(), PackageError> {
        let spec = self;
        let bad = |what: String| {
            Err(PackageError::Catalog(format!(
                "server `{}`: {what}",
                spec.name
            )))
        };
        if !valid_name(&spec.name) {
            return bad("invalid name".into());
        }
        if spec.program().is_empty() {
            return bad("empty command".into());
        }
        for (platform, download) in &spec.download {
            let is_hash = download.sha256.len() == 64
                && download.sha256.chars().all(|c| c.is_ascii_hexdigit());
            if !is_hash {
                return bad(format!("{platform}: sha256 must be 64 hex digits"));
            }
            if !contained(&download.bin) {
                return bad(format!(
                    "{platform}: bin `{}` escapes the package",
                    download.bin
                ));
            }
            if !(download.url.starts_with("https://") || download.url.starts_with("file://")) {
                return bad(format!("{platform}: url must be https:// or file://"));
            }
        }
        if let Some(cargo) = &spec.cargo {
            let ok = |s: &str| {
                !s.is_empty()
                    && !s.starts_with('-')
                    && s.chars()
                        .all(|c| c.is_ascii_alphanumeric() || "._-+".contains(c))
            };
            if !ok(&cargo.name) || !ok(&cargo.version) || !cargo.features.iter().all(|f| ok(f)) {
                return bad("invalid crate, version or feature".into());
            }
        }
        for (manager, package) in &spec.system {
            let ok = |s: &str| {
                !s.is_empty()
                    && !s.starts_with('-')
                    && s.chars()
                        .all(|c| c.is_ascii_alphanumeric() || "@._-+".contains(c))
            };
            if !ok(manager) || !ok(package) {
                return bad("invalid system package name".into());
            }
        }
        Ok(())
    }
}

impl ServerCatalog {
    /// Ruvi's built-in catalog (`servers.toml`).
    #[must_use]
    pub fn builtin() -> Self {
        Self::from_toml(include_str!("servers.toml")).unwrap_or_default()
    }

    /// Parses a catalog in the `servers.toml` format.
    ///
    /// # Errors
    /// Returns [`PackageError::Catalog`] for invalid TOML, names, paths or checksums.
    pub fn from_toml(text: &str) -> Result<Self, PackageError> {
        let file: ServerCatalogFile =
            toml::from_str(text).map_err(|e| PackageError::Catalog(e.to_string()))?;
        let mut catalog = Self::default();
        for spec in file.server {
            spec.validate()?;
            catalog.servers.insert(spec.name.clone(), spec);
        }
        Ok(catalog)
    }

    /// Adds or replaces entries from `other` (user catalogs override the built-in one).
    pub fn merge(&mut self, other: Self) {
        self.servers.extend(other.servers);
    }

    /// Looks up a server entry.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&ServerSpec> {
        self.servers.get(name)
    }

    /// All entries, sorted by name.
    pub fn iter(&self) -> impl Iterator<Item = &ServerSpec> {
        self.servers.values()
    }

    /// Servers that handle `language`, sorted by name.
    #[must_use]
    pub fn for_language(&self, language: &str) -> Vec<&ServerSpec> {
        self.servers
            .values()
            .filter(|s| s.languages.iter().any(|l| l == language))
            .collect()
    }
}

/// `<arch>-<os>` key used in [`ServerSpec::download`], e.g. `x86_64-linux`,
/// `aarch64-macos`, `x86_64-windows`.
#[must_use]
pub fn current_platform() -> String {
    format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS)
}

/// Manifest written into every installed server package.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServerManifest {
    /// Server name.
    pub name: String,
    /// Installed version.
    pub version: String,
    /// Executable, relative to the package directory.
    pub bin: String,
    /// The pinned prebuilt releases this version was installed from, per
    /// platform (recorded in `packages.lock`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub download: BTreeMap<String, Download>,
    /// The pinned crate, when that is how it was installed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cargo: Option<CargoSource>,
}

/// Reads `<servers_dir>/<name>/server.toml`.
#[must_use]
pub fn read_server_manifest(servers_dir: &Path, name: &str) -> Option<ServerManifest> {
    if !valid_name(name) {
        return None;
    }
    let text = std::fs::read_to_string(servers_dir.join(name).join(SERVER_MANIFEST)).ok()?;
    let manifest: ServerManifest = toml::from_str(&text).ok()?;
    (manifest.name == name && contained(&manifest.bin)).then_some(manifest)
}

/// Every installed server package, sorted by name.
#[must_use]
pub fn installed_servers(servers_dir: &Path) -> Vec<ServerManifest> {
    let Ok(entries) = std::fs::read_dir(servers_dir) else {
        return Vec::new();
    };
    let mut found: Vec<ServerManifest> = entries
        .filter_map(Result::ok)
        .filter_map(|e| read_server_manifest(servers_dir, e.file_name().to_str()?))
        .collect();
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

/// Absolute path of an installed server's executable, if it is installed.
#[must_use]
pub fn installed_server_bin(servers_dir: &Path, name: &str) -> Option<PathBuf> {
    let manifest = read_server_manifest(servers_dir, name)?;
    let bin = servers_dir.join(name).join(manifest.bin);
    bin.is_file().then_some(bin)
}

/// Finds `program` in `extra_paths` (searched first) and then `$PATH`.
/// A `program` containing a path separator is returned as is if it exists.
#[must_use]
pub fn find_program(program: &str, extra_paths: &[PathBuf]) -> Option<PathBuf> {
    if program.is_empty() {
        return None;
    }
    let as_path = Path::new(program);
    if as_path.components().count() > 1 {
        return as_path.is_file().then(|| as_path.to_path_buf());
    }
    let path_var = std::env::var_os("PATH").unwrap_or_default();
    let dirs = extra_paths
        .iter()
        .cloned()
        .chain(std::env::split_paths(&path_var));
    let exts: Vec<String> = if cfg!(windows) {
        vec![String::new(), ".exe".into(), ".cmd".into(), ".bat".into()]
    } else {
        vec![String::new()]
    };
    for dir in dirs {
        for ext in &exts {
            let candidate = dir.join(format!("{program}{ext}"));
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

/// Where a server's executable was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerLocation {
    /// Installed by Ruvi in its data directory.
    Installed(PathBuf),
    /// Found in `tools.extra_paths` or `$PATH` (system package, rustup, Mason, ...).
    System(PathBuf),
}

impl ServerLocation {
    /// The executable path.
    #[must_use]
    pub fn path(&self) -> &Path {
        match self {
            Self::Installed(p) | Self::System(p) => p,
        }
    }
}

/// Locates the executable for `spec`: Ruvi's own package first, then
/// `extra_paths`, then `$PATH`.
#[must_use]
pub fn locate_server(
    spec: &ServerSpec,
    servers_dir: &Path,
    extra_paths: &[PathBuf],
) -> Option<ServerLocation> {
    installed_server_bin(servers_dir, &spec.name)
        .map(ServerLocation::Installed)
        .or_else(|| find_program(spec.program(), extra_paths).map(ServerLocation::System))
}

/// Downloads and installs server `name` from `catalog` into
/// `<servers_dir>/<name>/`, replacing any previous install.
///
/// Uses the prebuilt release for [`current_platform`] when the catalog has
/// one, otherwise `cargo install --locked` of the pinned crate. A server with
/// neither fails with [`PackageError::NotInstallable`].
///
/// # Errors
/// Fails if the server is unknown, has no build for this platform, a tool
/// (`curl`, `tar`, `unzip`, `gzip`, `cargo`) is missing or fails, or the
/// checksum does not match.
pub fn install_server(
    catalog: &ServerCatalog,
    servers_dir: &Path,
    name: &str,
) -> Result<ServerManifest, PackageError> {
    install_server_for(catalog, servers_dir, name, &current_platform())
}

/// [`install_server`] for an explicit platform key (used by tests).
///
/// # Errors
/// See [`install_server`].
pub fn install_server_for(
    catalog: &ServerCatalog,
    servers_dir: &Path,
    name: &str,
    platform: &str,
) -> Result<ServerManifest, PackageError> {
    install_server_pinned(catalog, servers_dir, name, platform, None)
}

/// Installs server `name`, at the version pinned in `lock` when it has one
/// (with that version's recorded downloads and checksums), else at the
/// catalog's version.
///
/// Atomic: the server is downloaded, checked and unpacked in a staging
/// directory, and replaces the installed version (kept as the previous
/// version, see [`super::store`]) only once it is complete.
///
/// # Errors
/// See [`install_server`].
pub fn install_server_pinned(
    catalog: &ServerCatalog,
    servers_dir: &Path,
    name: &str,
    platform: &str,
    lock: Option<&super::lock::Lockfile>,
) -> Result<ServerManifest, PackageError> {
    let mut spec = catalog
        .get(name)
        .ok_or_else(|| PackageError::Unknown(name.to_owned()))?
        .clone();
    if let Some(locked) = lock.and_then(|l| l.server(name)) {
        spec.version.clone_from(&locked.version);
        spec.download.clone_from(&locked.download);
        spec.cargo.clone_from(&locked.cargo);
        spec.validate()?;
    }
    let err = |message: String| PackageError::Install {
        name: name.to_owned(),
        message,
    };
    // Work next to the destination so the final rename never crosses filesystems.
    let work = super::store::staging_dir(servers_dir).map_err(|e| err(e.to_string()))?;
    let pkg = work.path().join("pkg");
    std::fs::create_dir_all(&pkg).map_err(|e| err(e.to_string()))?;

    let bin = if let Some(download) = spec.download.get(platform) {
        let file = work.path().join("download");
        fetch(&download.url, &file).map_err(err)?;
        verify_sha256(&file, &download.sha256).map_err(err)?;
        unpack(download, &file, &pkg).map_err(err)?;
        download.bin.clone()
    } else if let Some(cargo) = &spec.cargo {
        cargo_install(cargo, &pkg).map_err(err)?;
        let ext = if cfg!(windows) { ".exe" } else { "" };
        format!("bin/{}{ext}", spec.program())
    } else {
        return Err(PackageError::NotInstallable {
            name: name.to_owned(),
            message: spec.missing_message(),
        });
    };

    let bin_path = pkg.join(&bin);
    if !bin_path.is_file() {
        return Err(err(format!("`{bin}` is missing from the package")));
    }
    make_executable(&bin_path).map_err(|e| err(e.to_string()))?;
    let manifest = ServerManifest {
        name: name.to_owned(),
        version: spec.version.clone(),
        bin,
        download: spec.download.clone(),
        cargo: spec.cargo.clone(),
    };
    let text = toml::to_string(&manifest).map_err(|e| err(e.to_string()))?;
    std::fs::write(pkg.join(SERVER_MANIFEST), text).map_err(|e| err(e.to_string()))?;
    super::store::commit(servers_dir, name, &pkg).map_err(|e| err(e.to_string()))?;
    Ok(manifest)
}

/// Removes an installed server. Returns `false` if it was not installed.
///
/// The package is kept as the previous version, so the removal can be undone
/// (see [`super::store::restore_previous`]).
///
/// # Errors
/// Fails if the directory cannot be moved.
pub fn remove_server(servers_dir: &Path, name: &str) -> Result<bool, PackageError> {
    if read_server_manifest(servers_dir, name).is_none() {
        return Ok(false);
    }
    super::store::remove(servers_dir, name).map_err(|e| PackageError::Install {
        name: name.to_owned(),
        message: e.to_string(),
    })
}

fn run(program: &str, args: &[&OsStr], stdout: Option<&Path>) -> Result<(), String> {
    let mut cmd = Command::new(program);
    cmd.args(args).stdin(Stdio::null()).stderr(Stdio::piped());
    if let Some(path) = stdout {
        let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
        cmd.stdout(file);
    } else {
        cmd.stdout(Stdio::null());
    }
    let output = cmd.output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            format!("`{program}` is not installed (it is needed to install language servers)")
        } else {
            format!("could not run {program}: {e}")
        }
    })?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{program} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

fn fetch(url: &str, dest: &Path) -> Result<(), String> {
    if let Some(local) = url.strip_prefix("file://") {
        return std::fs::copy(local, dest)
            .map(|_| ())
            .map_err(|e| format!("{url}: {e}"));
    }
    run(
        "curl",
        &[
            OsStr::new("--fail"),
            OsStr::new("--silent"),
            OsStr::new("--show-error"),
            OsStr::new("--location"),
            OsStr::new("--proto"),
            OsStr::new("=https"),
            OsStr::new("--proto-redir"),
            OsStr::new("=https"),
            OsStr::new("--output"),
            dest.as_os_str(),
            OsStr::new("--"),
            OsStr::new(url),
        ],
        None,
    )
}

/// Lowercase hex SHA-256 of a file, as used in [`Download::sha256`].
///
/// # Errors
/// Fails if the file cannot be read.
pub fn sha256_file(file: &Path) -> std::io::Result<String> {
    let mut hasher = Sha256::new();
    let mut reader = std::fs::File::open(file)?;
    // sha2 0.11 no longer implements `io::Write`; feed it in chunks instead.
    #[expect(clippy::large_stack_arrays, reason = "one 64 KiB buffer, no recursion")]
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = std::io::Read::read(&mut reader, &mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

fn verify_sha256(file: &Path, expected: &str) -> Result<(), String> {
    let actual = sha256_file(file).map_err(|e| e.to_string())?;
    if actual.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(format!(
            "checksum mismatch: expected {expected}, got {actual}"
        ))
    }
}

fn unpack(download: &Download, file: &Path, pkg: &Path) -> Result<(), String> {
    let bin = pkg.join(&download.bin);
    if let Some(parent) = bin.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    match download.archive {
        Archive::Binary => std::fs::copy(file, &bin)
            .map(|_| ())
            .map_err(|e| e.to_string()),
        Archive::Gz => run("gzip", &[OsStr::new("-dc"), file.as_os_str()], Some(&bin)),
        Archive::TarGz => run(
            "tar",
            &[
                OsStr::new("-xzf"),
                file.as_os_str(),
                OsStr::new("-C"),
                pkg.as_os_str(),
            ],
            None,
        ),
        // Windows 10+ ships bsdtar, which reads zip archives.
        Archive::Zip if cfg!(windows) => run(
            "tar",
            &[
                OsStr::new("-xf"),
                file.as_os_str(),
                OsStr::new("-C"),
                pkg.as_os_str(),
            ],
            None,
        ),
        Archive::Zip => run(
            "unzip",
            &[
                OsStr::new("-q"),
                OsStr::new("-o"),
                file.as_os_str(),
                OsStr::new("-d"),
                pkg.as_os_str(),
            ],
            None,
        ),
    }
}

fn cargo_install(cargo: &CargoSource, pkg: &Path) -> Result<(), String> {
    let version = format!("={}", cargo.version);
    let features = cargo.features.join(",");
    let mut args: Vec<&OsStr> = vec![
        OsStr::new("install"),
        OsStr::new("--locked"),
        OsStr::new("--root"),
        pkg.as_os_str(),
        OsStr::new("--version"),
        OsStr::new(&version),
    ];
    if !features.is_empty() {
        args.push(OsStr::new("--features"));
        args.push(OsStr::new(&features));
    }
    args.push(OsStr::new("--"));
    args.push(OsStr::new(&cargo.name));
    run("cargo", &args, None)
}

#[cfg(unix)]
fn make_executable(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = std::fs::metadata(path)?.permissions();
    perms.set_mode(perms.mode() | 0o755);
    std::fs::set_permissions(path, perms)
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
#[path = "servers_tests.rs"]
mod tests;
