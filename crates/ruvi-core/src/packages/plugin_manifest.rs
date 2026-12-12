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
//! build = ["cargo", "build", "--release", "--locked"]
//!
//! [activation]
//! commands = [{ name = "Store", desc = "Open the package store" }]
//! keys = [{ mode = "n", lhs = "<leader>ps", command = "Store", desc = "Package store" }]
//!
//! [permissions]
//! request = ["ui", "packages-read", "packages-write"]
//! ```

use std::path::{Component, Path};

use serde::{Deserialize, Serialize};

use super::PackageError;
use super::plugins::valid_name;
use crate::plugin_api::{Capability, EVENT_NAMES, PROTOCOL_VERSION};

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
    /// How to build and start it.
    pub run: Run,
    /// When to start it.
    #[serde(default)]
    pub activation: Activation,
    /// What it needs.
    #[serde(default)]
    pub permissions: Permissions,
}

/// `[plugin]`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct About {
    /// Must equal the `name` of the `[[plugin]]` entry that installed it.
    pub name: String,
    /// The plugin's own version (informational; releases are git tags).
    pub version: String,
    /// Protocol version the plugin speaks ([`PROTOCOL_VERSION`]).
    pub protocol: u32,
    /// One line shown in `:Packages`.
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
    /// Optional build step, run once after install and after each update,
    /// in the plugin's source directory and inside the same sandbox.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub build: Vec<String>,
}

/// `[activation]`: the plugin starts on the first of these, never at startup
/// unless `startup = true`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Activation {
    /// Ex commands the plugin adds (`:Store`).
    #[serde(default)]
    pub commands: Vec<CommandDecl>,
    /// Default keys for those commands. Users can rebind them in `config.toml`.
    #[serde(default)]
    pub keys: Vec<KeyDecl>,
    /// Start when a buffer of one of these filetypes is opened.
    #[serde(default)]
    pub filetypes: Vec<String>,
    /// Start on the first of these editor events ([`EVENT_NAMES`]).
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
}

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
    /// `allow = [...]` in the plugin's `[[plugin]]` entry.
    #[serde(default)]
    pub request: Vec<Capability>,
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
        check_argv(&self.run.command, "run.command", false).map_err(bad)?;
        check_argv(&self.run.build, "run.build", true).map_err(bad)?;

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
            if a.commands[..i].iter().any(|o| o.name == c.name) {
                return Err(bad(format!("command `{}` is declared twice", c.name)));
            }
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

fn check_argv(argv: &[String], field: &str, may_be_empty: bool) -> Result<(), String> {
    let Some(program) = argv.first() else {
        return if may_be_empty {
            Ok(())
        } else {
            Err(format!("{field} must name a program"))
        };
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

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"
[plugin]
name = "store"
version = "0.1.0"
protocol = 1
description = "A friendlier package store"

[run]
command = ["target/release/ruvi-store"]
build = ["cargo", "build", "--release", "--locked"]

[activation]
commands = [{ name = "Store", desc = "Open the package store" }]
keys = [{ mode = "n", lhs = "<leader>ps", command = "Store", desc = "Package store" }]

[permissions]
request = ["ui", "packages-read", "packages-write"]
"#;

    fn err(text: &str) -> String {
        PluginManifestFile::parse(text, "store")
            .unwrap_err()
            .to_string()
    }

    #[test]
    fn parses_the_documented_example() {
        let m = PluginManifestFile::parse(GOOD, "store").unwrap();
        assert_eq!(m.run.command, ["target/release/ruvi-store"]);
        assert_eq!(
            m.permissions.request,
            [
                Capability::Ui,
                Capability::PackagesRead,
                Capability::PackagesWrite
            ]
        );
        assert!(m.has_activation());
        assert!(!m.activation.startup);
    }

    #[test]
    fn rejects_another_name_or_protocol() {
        assert!(
            err(&GOOD.replace("name = \"store\"", "name = \"other\"")).contains("expected `store`")
        );
        assert!(err(&GOOD.replace("protocol = 1", "protocol = 2")).contains("speaks 1"));
    }

    #[test]
    fn programs_stay_inside_the_plugin() {
        for bad in ["/usr/bin/sh", "../escape", "bin/../../x"] {
            let text = GOOD.replace("target/release/ruvi-store", bad);
            assert!(err(&text).contains("relative path"), "{bad}");
        }
        let path_lookup = GOOD.replace("target/release/ruvi-store", "python3\", \"main.py");
        assert!(PluginManifestFile::parse(&path_lookup, "store").is_ok());
        let empty = GOOD.replace("[\"target/release/ruvi-store\"]", "[]");
        assert!(err(&empty).contains("must name a program"));
    }

    #[test]
    fn rejects_unknown_capabilities_events_and_fields() {
        assert!(err(&GOOD.replace("\"packages-write\"", "\"root\"")).contains("invalid"));
        let ev = GOOD.replace("[activation]", "[activation]\nevents = [\"BufEnter\"]");
        assert!(err(&ev).contains("event `BufEnter`"));
        assert!(err(&GOOD.replace("[run]", "[run]\nshell = true")).contains("unknown field"));
    }

    #[test]
    fn keys_must_point_at_declared_commands() {
        assert!(
            err(&GOOD.replace("command = \"Store\"", "command = \"Shop\""))
                .contains("not in activation.commands")
        );
        assert!(err(&GOOD.replace("mode = \"n\"", "mode = \"c\"")).contains("mode `c`"));
    }

    #[test]
    fn command_names_cannot_shadow_builtins() {
        assert!(valid_command_name("Store"));
        assert!(valid_command_name("OpencodeAsk2"));
        for bad in ["store", "w", "", "Store!", "Sto re"] {
            assert!(!valid_command_name(bad), "{bad}");
        }
    }

    #[test]
    fn load_refuses_missing_and_oversized_files() {
        let dir = tempfile::tempdir().unwrap();
        assert!(PluginManifestFile::load(dir.path(), "store").is_err());
        std::fs::write(dir.path().join(MANIFEST_NAME), GOOD).unwrap();
        assert!(PluginManifestFile::load(dir.path(), "store").is_ok());
        let big = "#".repeat(usize::try_from(MAX_MANIFEST_LEN).unwrap() + 1);
        std::fs::write(dir.path().join(MANIFEST_NAME), big).unwrap();
        assert!(
            PluginManifestFile::load(dir.path(), "store")
                .unwrap_err()
                .to_string()
                .contains("larger")
        );
    }
}
