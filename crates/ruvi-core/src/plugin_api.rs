//! Shared vocabulary of the external plugin API (T7.1/T7.2).
//!
//! External plugins are separate programs that talk to Ruvi over JSON-RPC on
//! stdio (see `ruvi_protocols::plugin` and `:help plugin-api`). This module
//! holds the parts that both the package manager (which reads `config.toml`
//! and `ruvi-plugin.toml`) and the protocol layer need: the protocol version,
//! the [`Capability`] permissions and the editor event names.
//!
//! Plugins are **secure by default**: a plugin can only use what its manifest
//! asks for *and* the user allowed in its `[plugins.<name>]` table. Everything else
//! is refused.

use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Version of the plugin protocol this Ruvi speaks.
///
/// A plugin states the version it was written for in `ruvi-plugin.toml`
/// (`protocol = 1`) and again in its `initialize` answer. Ruvi refuses to start
/// a plugin written for another version.
pub const PROTOCOL_VERSION: u32 = 1;

/// A permission a plugin can ask for.
///
/// Serialized in kebab-case (`"editor-read"`), which is also how it is written
/// in `ruvi-plugin.toml` and in `allow = [...]` in `config.toml`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Capability {
    /// Open floating windows and panels, show messages, and add commands and
    /// keys at run time.
    Ui,
    /// Read buffers, the cursor and the mode, and receive editor events.
    EditorRead,
    /// Change buffer text. Each call is one undoable change.
    EditorWrite,
    /// List grammars, language servers and plugins with their status.
    PackagesRead,
    /// Install, update, remove and roll back packages.
    PackagesWrite,
    /// Open network connections (enforced by the sandbox).
    Network,
    /// Read files in the project (enforced by the sandbox).
    ProjectRead,
    /// Create and change files in the project (enforced by the sandbox).
    ProjectWrite,
    /// Start other programs (enforced by the sandbox).
    Exec,
    /// Listen on a local Unix socket in the plugin's own data directory
    /// (enforced by the sandbox).
    ListenLocal,
    /// Create worktrees and commits in the project's `.git` directory
    /// (hooks and config stay protected under bubblewrap).
    GitWrite,
    /// Propose file edits for the user to review and accept or reject.
    Review,
}

impl Capability {
    /// Every capability, in documentation order.
    pub const ALL: [Self; 12] = [
        Self::Ui,
        Self::EditorRead,
        Self::EditorWrite,
        Self::PackagesRead,
        Self::PackagesWrite,
        Self::Network,
        Self::ProjectRead,
        Self::ProjectWrite,
        Self::Exec,
        Self::ListenLocal,
        Self::GitWrite,
        Self::Review,
    ];

    /// The name used in TOML and JSON (`"editor-read"`).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Ui => "ui",
            Self::EditorRead => "editor-read",
            Self::EditorWrite => "editor-write",
            Self::PackagesRead => "packages-read",
            Self::PackagesWrite => "packages-write",
            Self::Network => "network",
            Self::ProjectRead => "project-read",
            Self::ProjectWrite => "project-write",
            Self::Exec => "exec",
            Self::ListenLocal => "listen-local",
            Self::GitWrite => "git-write",
            Self::Review => "review",
        }
    }

    /// One line saying what the capability lets a plugin do, for prompts and
    /// `:help plugin-api`.
    #[must_use]
    pub const fn describe(self) -> &'static str {
        match self {
            Self::Ui => "open windows and panels, show messages, add commands and keys",
            Self::EditorRead => "read your buffers, cursor and mode, and see editor events",
            Self::EditorWrite => "change the text of your buffers (each change can be undone)",
            Self::PackagesRead => "list grammars, language servers and plugins",
            Self::PackagesWrite => "install, update, remove and roll back packages",
            Self::Network => "connect to the network",
            Self::ProjectRead => "read files in the project",
            Self::ProjectWrite => "create and change files in the project",
            Self::Exec => "start other programs",
            Self::ListenLocal => "listen on a local Unix socket in its data directory",
            Self::GitWrite => "create worktrees and commits in the project's git repository",
            Self::Review => "propose file edits for you to review and accept or reject",
        }
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The name is not a known [`Capability`].
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("unknown capability `{0}`")]
pub struct UnknownCapability(pub String);

impl FromStr for Capability {
    type Err = UnknownCapability;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|c| c.name() == s)
            .ok_or_else(|| UnknownCapability(s.to_owned()))
    }
}

/// What a plugin may do: the capabilities it asked for that the user allowed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grants {
    /// Asked for and allowed.
    pub granted: BTreeSet<Capability>,
    /// Asked for but not allowed. Ruvi tells the user, and calls that need
    /// one of these fail with a permission error.
    pub missing: BTreeSet<Capability>,
}

impl Grants {
    /// Intersects what the manifest `requested` with what the user `allowed`.
    ///
    /// A capability the user allowed but the plugin never asked for is not
    /// granted: a plugin cannot gain a permission by asking for it later.
    #[must_use]
    pub fn resolve(requested: &[Capability], allowed: &[Capability]) -> Self {
        let allowed: BTreeSet<Capability> = allowed.iter().copied().collect();
        let (granted, missing) = requested.iter().partition(|c| allowed.contains(c));
        Self { granted, missing }
    }

    /// Whether the plugin may use `capability`.
    #[must_use]
    pub fn allows(&self, capability: Capability) -> bool {
        self.granted.contains(&capability)
    }
}

/// Editor events a plugin can start on (`[activation] events`) and subscribe
/// to. These are the plugin-facing names of the host's lifecycle events.
pub const EVENT_NAMES: &[&str] = &[
    "BufReadPost",
    "BufWritePost",
    "InsertEnter",
    "InsertLeave",
    "TextYankPost",
    "CursorHold",
    "ColorScheme",
    "FileDidRename",
    "TextChanged",
    "CursorMoved",
    "ModeChanged",
    "SelectionChanged",
];

/// The events of [`EVENT_NAMES`] that report the editor's state rather than
/// a lifecycle step. Ruvi compares that state once per screen update and
/// sends at most one of each per update, so typing never floods a plugin.
pub const STATE_EVENT_NAMES: &[&str] = &[
    "TextChanged",
    "CursorMoved",
    "ModeChanged",
    "SelectionChanged",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip_through_from_str() {
        for c in Capability::ALL {
            assert_eq!(c.name().parse::<Capability>(), Ok(c));
            assert_eq!(c.to_string(), c.name());
            assert_ne!(c.describe(), "");
        }
        assert!("root".parse::<Capability>().is_err());
    }

    #[test]
    fn grants_only_what_was_both_requested_and_allowed() {
        let g = Grants::resolve(
            &[Capability::Ui, Capability::PackagesWrite],
            &[Capability::Ui, Capability::Network],
        );
        assert!(g.allows(Capability::Ui));
        assert!(
            !g.allows(Capability::Network),
            "allowed but never requested"
        );
        assert!(!g.allows(Capability::PackagesWrite));
        assert_eq!(
            g.missing.into_iter().collect::<Vec<_>>(),
            [Capability::PackagesWrite]
        );
    }

    #[test]
    fn nothing_is_granted_by_default() {
        let g = Grants::resolve(&Capability::ALL, &[]);
        assert!(g.granted.is_empty());
        assert_eq!(g.missing.len(), Capability::ALL.len());
    }
}
