//! `ruvi-plugin.toml`: what an external plugin says about itself.
//!
//! Every plugin repository has this file at its root. It names the program to
//! run, when to start it (lazy activation), and which [`Capability`]s it
//! needs. Ruvi reads it from the installed source; nothing in the plugin runs
//! to produce it.
//!
//! ```toml
//! [plugin]
//! name = "store"
//! version = "0.1.0"
//! protocol = 1
//! description = "A friendlier package store"
//!
//! [run]
//! command = ["target/release/ruvi-store"]
//!
//! [release]
//! assets = { x86_64-linux = "ruvi-store-x86_64-linux", aarch64-macos = "ruvi-store-aarch64-macos" }
//!
//! [activation]
//! commands = [{ name = "Store", desc = "Open the package store" }]
//! keys = [{ mode = "n", lhs = "<leader>ys", command = "Store", desc = "Package store" }]
//!
//! [permissions]
//! request = ["ui", "packages-read", "packages-write"]
//! sites = ["api.example.com"]
//! ```

use std::collections::BTreeMap;
use std::path::{Component, Path};

use serde::{Deserialize, Deserializer, Serialize};

use super::PackageError;
use super::plugins::valid_name;
use super::services::ServiceDecl;
use crate::plugin_api::{Capability, EVENT_NAMES, PROTOCOL_VERSION};
use crate::site::Site;

/// File name of the manifest, at the root of the plugin's source.
pub const MANIFEST_NAME: &str = "ruvi-plugin.toml";

/// Largest manifest Ruvi reads. A manifest is a few hundred bytes; anything
/// near this is not one.
pub const MAX_MANIFEST_LEN: u64 = 64 * 1024;

/// Modes a manifest key can be bound in (`n` Normal, `x` Visual, `i` Insert).
pub const KEY_MODES: &[&str] = &["n", "x", "i"];

/// Contents of `ruvi-plugin.toml`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PluginManifestFile {
    /// Who the plugin is.
    pub plugin: About,
    /// How to start it.
    pub run: Run,
    /// Prebuilt executables published in the plugin's releases.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<Release>,
    /// When to start it.
    #[serde(default)]
    pub activation: Activation,
    /// What it needs.
    #[serde(default)]
    pub permissions: Permissions,
    /// Helper executables its config lists (decision 0025).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidecars: Option<SidecarsDecl>,
    /// A program of its own that goes on after Ruvi closes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<ServiceDecl>,
}

/// `[sidecars]`: where in the plugin's config the sidecar tables are.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SidecarsDecl {
    /// Keys of the plugin's config whose tables with a `url` are sidecars
    /// (`"agents"` for `[plugin.<name>.config.agents.<id>]`). The manifest
    /// writes one key as text, and several as a list.
    #[serde(deserialize_with = "one_or_more")]
    pub config: Vec<String>,
}

impl SidecarsDecl {
    fn check(&self) -> Result<(), String> {
        if self.config.is_empty() {
            return Err("sidecars.config names no config key".to_owned());
        }
        for (at, key) in self.config.iter().enumerate() {
            if !valid_name(key) {
                return Err(format!("sidecars.config `{key}` is not a config key"));
            }
            if self.config[..at].contains(key) {
                return Err(format!("sidecars.config names `{key}` twice"));
            }
        }
        Ok(())
    }
}

/// Reads a text, or a list of them.
fn one_or_more<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged, expecting = "expected a config key, or a list of them")]
    enum Keys {
        One(String),
        More(Vec<String>),
    }
    Ok(match Keys::deserialize(from)? {
        Keys::One(key) => vec![key],
        Keys::More(keys) => keys,
    })
}

/// `[plugin]`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct About {
    /// Must equal the `name` of the `[plugin.<name>]` table that installed it.
    pub name: String,
    /// The plugin's own version (informational; releases are git tags).
    pub version: String,
    /// Protocol version the plugin speaks ([`PROTOCOL_VERSION`]).
    pub protocol: u32,
    /// One line shown in `:packages`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// `[run]`: programs as argument lists. There is never a shell.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Run {
    /// The program and its arguments. A first element with a `/` is a path
    /// inside the plugin's source (`target/release/x`, `bin/x.py`); without
    /// one it is looked up in `$PATH` (`python3`, `node`).
    pub command: Vec<String>,
}

/// `[release]`: the plugin ships a prebuilt executable per platform, so
/// nobody builds it on install (decision 0014).
///
/// Each release of the plugin (the git tag that `version` resolves to)
/// carries one asset per platform plus a [`CHECKSUMS_ASSET`] file. Ruvi
/// downloads the asset for this platform, checks its SHA-256 and puts it at
/// the path `run.command` names.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Release {
    /// Asset file name per platform (`x86_64-linux`, `aarch64-macos`, see
    /// [`super::servers::current_platform`]). A name ending in `.gz` is a
    /// gzip-compressed executable; anything else is the executable itself.
    pub assets: BTreeMap<String, String>,
}

/// Name of the release asset that lists the SHA-256 of every other asset,
/// one `<hex>  <file name>` line each (the output of `sha256sum`).
pub const CHECKSUMS_ASSET: &str = "SHA256SUMS";

/// `[activation]`: the plugin starts on the first of these, never at startup
/// unless `startup = true`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Activation {
    /// Ex commands the plugin adds (`:store`).
    #[serde(default)]
    pub commands: Vec<CommandDecl>,
    /// Default keys for those commands. Users can rebind them in `config.toml`.
    #[serde(default)]
    pub keys: Vec<KeyDecl>,
    /// Start when a buffer of one of these filetypes is opened.
    #[serde(default)]
    pub filetypes: Vec<String>,
    /// Start on the first of these editor events ([`EVENT_NAMES`]). The plugin
    /// is sent the events themselves only with `editor-read`.
    #[serde(default)]
    pub events: Vec<String>,
    /// Start right after the first frame. For plugins that must watch
    /// something outside Ruvi (an AI daemon, say). Never delays startup.
    #[serde(default)]
    pub startup: bool,
}

/// An Ex command declared by a plugin.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CommandDecl {
    /// Command name: starts with an uppercase ASCII letter, then letters and
    /// digits (like Vim user commands), so it never shadows a built-in.
    pub name: String,
    /// Shown in which-key, the command picker and completion.
    #[serde(default)]
    pub desc: String,
    /// Values offered when completing the command's first argument
    /// (`:harness new`), without starting the plugin.
    #[serde(default)]
    pub args: Vec<ArgDecl>,
    /// Ask the running plugin (`command/complete`) for argument completions
    /// too, for values only it knows (`:harness open claude-1`).
    #[serde(default)]
    pub complete: bool,
}

/// One value a command's first argument can take.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ArgDecl {
    /// The value, one word (`new`).
    pub name: String,
    /// Shown next to it in completion.
    #[serde(default)]
    pub desc: String,
}

/// Most `args` one command may declare.
pub const MAX_COMMAND_ARGS: usize = 256;

/// A default key for one of the plugin's commands.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct KeyDecl {
    /// Mode ([`KEY_MODES`]).
    pub mode: String,
    /// Key sequence in Vim notation (`<leader>ps`).
    pub lhs: String,
    /// One of the plugin's `commands`.
    pub command: String,
    /// Shown in which-key.
    #[serde(default)]
    pub desc: String,
}

/// `[permissions]`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Permissions {
    /// Capabilities the plugin asks for. The user grants them with
    /// `allow = [...]` in the plugin's `[plugin.<name>]` table.
    #[serde(default)]
    pub request: Vec<Capability>,
    /// Sites the plugin needs. The user allows them with `sites = [...]` in
    /// the plugin's table.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sites: Vec<Site>,
}

impl PluginManifestFile {
    /// Parses and validates a manifest for the plugin called `expected_name`.
    ///
    /// # Errors
    /// [`PackageError::Plugin`] naming the field that is wrong.
    pub fn parse(text: &str, expected_name: &str) -> Result<Self, PackageError> {
        let manifest: Self = toml::from_str(text).map_err(|e| PackageError::Plugin {
            name: expected_name.to_owned(),
            message: format!("invalid {MANIFEST_NAME}: {e}"),
        })?;
        manifest.validate(expected_name)?;
        Ok(manifest)
    }

    /// Reads `<source>/ruvi-plugin.toml` and validates it.
    ///
    /// # Errors
    /// [`PackageError::Plugin`] when the file is missing, too large or invalid.
    pub fn load(source: &Path, expected_name: &str) -> Result<Self, PackageError> {
        let bad = |message: String| PackageError::Plugin {
            name: expected_name.to_owned(),
            message,
        };
        let path = source.join(MANIFEST_NAME);
        let meta = std::fs::symlink_metadata(&path)
            .map_err(|e| bad(format!("cannot read {MANIFEST_NAME}: {e}")))?;
        if !meta.is_file() {
            return Err(bad(format!("{MANIFEST_NAME} must be a regular file")));
        }
        if meta.len() > MAX_MANIFEST_LEN {
            return Err(bad(format!(
                "{MANIFEST_NAME} is larger than {MAX_MANIFEST_LEN} bytes"
            )));
        }
        let text = std::fs::read_to_string(&path)
            .map_err(|e| bad(format!("cannot read {MANIFEST_NAME}: {e}")))?;
        Self::parse(&text, expected_name)
    }

    /// Checks every field.
    ///
    /// # Errors
    /// [`PackageError::Plugin`] naming the field that is wrong.
    pub fn validate(&self, expected_name: &str) -> Result<(), PackageError> {
        let bad = |message: String| PackageError::Plugin {
            name: expected_name.to_owned(),
            message: format!("{MANIFEST_NAME}: {message}"),
        };
        if self.plugin.name != expected_name || !valid_name(&self.plugin.name) {
            return Err(bad(format!(
                "plugin.name is `{}`, expected `{expected_name}`",
                self.plugin.name
            )));
        }
        if self.plugin.protocol != PROTOCOL_VERSION {
            return Err(bad(format!(
                "plugin.protocol is {}, this Ruvi speaks {PROTOCOL_VERSION}",
                self.plugin.protocol
            )));
        }
        check_argv(&self.run.command, "run.command").map_err(bad)?;
        if let Some(release) = &self.release {
            check_release(release, &self.run.command).map_err(bad)?;
        }
        if let Some(service) = &self.service {
            service.check().map_err(bad)?;
        }
        if let Some(sidecars) = &self.sidecars {
            sidecars.check().map_err(bad)?;
        }

        let a = &self.activation;
        for c in &a.commands {
            if !valid_command_name(&c.name) {
                return Err(bad(format!(
                    "command `{}` must start with an uppercase letter and use only letters and digits",
                    c.name
                )));
            }
        }
        for (i, c) in a.commands.iter().enumerate() {
            if a.commands[..i]
                .iter()
                .any(|o| o.name.eq_ignore_ascii_case(&c.name))
            {
                return Err(bad(format!("command `{}` is declared twice", c.name)));
            }
            check_args(c).map_err(bad)?;
        }
        for k in &a.keys {
            if !KEY_MODES.contains(&k.mode.as_str()) {
                return Err(bad(format!(
                    "key `{}` has mode `{}`; use one of {KEY_MODES:?}",
                    k.lhs, k.mode
                )));
            }
            if k.lhs.is_empty() || k.lhs.chars().any(char::is_control) {
                return Err(bad("a key has an empty or invalid `lhs`".to_owned()));
            }
            if !a.commands.iter().any(|c| c.name == k.command) {
                return Err(bad(format!(
                    "key `{}` runs `{}`, which is not in activation.commands",
                    k.lhs, k.command
                )));
            }
        }
        for ft in &a.filetypes {
            if ft.is_empty() || !ft.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return Err(bad(format!("filetype `{ft}` is not a filetype name")));
            }
        }
        for ev in &a.events {
            if !EVENT_NAMES.contains(&ev.as_str()) {
                return Err(bad(format!(
                    "event `{ev}` is unknown; use one of {EVENT_NAMES:?}"
                )));
            }
        }
        Ok(())
    }

    /// Whether the plugin declares any way to be started.
    #[must_use]
    pub fn has_activation(&self) -> bool {
        let a = &self.activation;
        a.startup || !a.commands.is_empty() || !a.filetypes.is_empty() || !a.events.is_empty()
    }
}

/// `Store`, `OpencodeAsk`: uppercase ASCII first, then ASCII letters/digits.
#[must_use]
pub fn valid_command_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_uppercase()) && chars.all(|c| c.is_ascii_alphanumeric())
}

/// A command's `args` are single words, at most [`MAX_COMMAND_ARGS`].
fn check_args(command: &CommandDecl) -> Result<(), String> {
    if command.args.len() > MAX_COMMAND_ARGS {
        return Err(format!(
            "command `{}` declares more than {MAX_COMMAND_ARGS} args",
            command.name
        ));
    }
    for arg in &command.args {
        if arg.name.is_empty()
            || arg
                .name
                .chars()
                .any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(format!(
                "command `{}` has an arg `{}` that is not one word",
                command.name, arg.name
            ));
        }
    }
    Ok(())
}

fn check_argv(argv: &[String], field: &str) -> Result<(), String> {
    let Some(program) = argv.first() else {
        return Err(format!("{field} must name a program"));
    };
    if argv.iter().any(|a| a.contains('\0')) {
        return Err(format!("{field} must not contain NUL bytes"));
    }
    if program.is_empty() {
        return Err(format!("{field} has an empty program name"));
    }
    if program.contains('/') || program.contains('\\') {
        let path = Path::new(program);
        let inside = path
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
        if !inside {
            return Err(format!(
                "{field} program `{program}` must be a relative path inside the plugin (no `..`, not absolute)"
            ));
        }
    }
    Ok(())
}

/// A release puts its executable at `run.command`'s program, so that program
/// must be a path inside the plugin, and every asset a plain file name.
fn check_release(release: &Release, command: &[String]) -> Result<(), String> {
    let program = command.first().map_or("", String::as_str);
    if !program.contains('/') {
        return Err(format!(
            "with [release], run.command must be a path inside the plugin (like `bin/{program}`), \
             where Ruvi puts the downloaded executable"
        ));
    }
    check_assets(release, "release.assets")
}

/// Checks the assets of the manifest's `field`: at least one platform, plain
/// file names.
pub(crate) fn check_assets(release: &Release, field: &str) -> Result<(), String> {
    if release.assets.is_empty() {
        return Err(format!("{field} must list at least one platform"));
    }
    for (platform, asset) in &release.assets {
        if !valid_file_name(platform) {
            return Err(format!("{field}: `{platform}` is not a platform name"));
        }
        if !valid_file_name(asset) || asset == CHECKSUMS_ASSET {
            return Err(format!("{field}: `{asset}` is not a release file name"));
        }
    }
    Ok(())
}

/// A release file name: ASCII letters, digits, `.`, `_` and `-`, not starting
/// with `.` (so never a path or `..`).
#[must_use]
pub fn valid_file_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

#[cfg(test)]
#[path = "plugin_manifest_tests.rs"]
mod tests;
