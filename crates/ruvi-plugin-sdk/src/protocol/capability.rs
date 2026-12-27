//! Protocol version, plugin capabilities, and editor event names.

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
    /// Read `:help`, the keys in effect and the commands of plugins.
    HelpRead,
    /// Change buffer text. Each call is one undoable change.
    EditorWrite,
    /// List grammars, language servers and plugins with their status.
    PackagesRead,
    /// Install, update, remove and roll back packages.
    PackagesWrite,
    /// Ask the user to open a web page in their browser.
    OpenLinks,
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
    /// Run a program of its own outside the sandbox, which goes on after Ruvi
    /// closes.
    Service,
}

impl Capability {
    /// Every capability, in documentation order.
    pub const ALL: [Self; 14] = [
        Self::Ui,
        Self::EditorRead,
        Self::HelpRead,
        Self::EditorWrite,
        Self::PackagesRead,
        Self::PackagesWrite,
        Self::OpenLinks,
        Self::ProjectRead,
        Self::ProjectWrite,
        Self::Exec,
        Self::ListenLocal,
        Self::GitWrite,
        Self::Review,
        Self::Service,
    ];

    /// The name used in TOML and JSON (`"editor-read"`).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Ui => "ui",
            Self::EditorRead => "editor-read",
            Self::HelpRead => "help-read",
            Self::EditorWrite => "editor-write",
            Self::PackagesRead => "packages-read",
            Self::PackagesWrite => "packages-write",
            Self::OpenLinks => "open-links",
            Self::ProjectRead => "project-read",
            Self::ProjectWrite => "project-write",
            Self::Exec => "exec",
            Self::ListenLocal => "listen-local",
            Self::GitWrite => "git-write",
            Self::Review => "review",
            Self::Service => "service",
        }
    }

    /// One line saying what the capability lets a plugin do, for prompts and
    /// `:help plugin-api`.
    #[must_use]
    pub const fn describe(self) -> &'static str {
        match self {
            Self::Ui => "open windows and panels, show messages, add commands and keys",
            Self::EditorRead => "read your buffers, cursor and mode, and see editor events",
            Self::HelpRead => "read :help, what your keys do and the commands of plugins",
            Self::EditorWrite => "change the text of your buffers (each change can be undone)",
            Self::PackagesRead => "list grammars, language servers and plugins",
            Self::PackagesWrite => "install, update, remove and roll back packages",
            Self::OpenLinks => "ask you to open web pages in your browser",
            Self::ProjectRead => "read files in the project",
            Self::ProjectWrite => "create and change files in the project",
            Self::Exec => "start other programs",
            Self::ListenLocal => "listen on a local Unix socket in its data directory",
            Self::GitWrite => "create worktrees and commits in the project's git repository",
            Self::Review => "propose file edits for you to review and accept or reject",
            Self::Service => {
                "run a program of its own outside the sandbox, which goes on after Ruvi closes"
            }
        }
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The name is not a known [`Capability`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownCapability(pub String);

impl fmt::Display for UnknownCapability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown capability `{}`", self.0)
    }
}

impl std::error::Error for UnknownCapability {}

impl FromStr for Capability {
    type Err = UnknownCapability;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|c| c.name() == s)
            .ok_or_else(|| UnknownCapability(s.to_owned()))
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
