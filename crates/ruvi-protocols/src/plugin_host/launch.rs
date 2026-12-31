//! What a plugin starts with.

use std::path::PathBuf;

use ruvi_core::sandbox::{Limits, OwnFiles, ProjectRoot, SandboxLauncher};
use serde_json::{Map, Value};

use crate::plugin::Capability;
use crate::site_filter::LiveSites;

/// Everything needed to start a plugin process.
#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    /// Plugin name (the `[plugin.<name>]` name; also the data directory name).
    pub name: String,
    /// Program and arguments from `[run] command` in `ruvi-plugin.toml`. The
    /// program is run directly, never through a shell. A relative path that
    /// contains a `/` is resolved against `cwd`.
    pub command: Vec<String>,
    /// Working directory: the plugin's source directory.
    pub cwd: PathBuf,
    /// Directory the plugin owns for its state (created before the start).
    pub data_dir: PathBuf,
    /// The project, when Ruvi found one. Every start gets this same folder.
    pub root: Option<ProjectRoot>,
    /// Ruvi's own files, which no plugin may change.
    pub own_files: OwnFiles,
    /// What the plugin may do, sent in `initialize`.
    pub granted: Vec<Capability>,
    /// The sites it reaches, through a filter Ruvi runs; `None` when its
    /// manifest lists none. With `Some`, even an empty one, it starts only in
    /// bubblewrap (`:help plugin-sites`).
    pub sites: Option<LiveSites>,
    /// Where the plugin's service answers, in a folder of its own that the
    /// plugin sees. `None` when it can't have one.
    pub service_socket: Option<PathBuf>,
    /// How to start the plugin in its sandbox: `ruvi --sandbox-exec <rules>
    /// -- <command>`, inside bubblewrap when installed (`:help
    /// plugin-sandbox`). `None` runs the plugin directly, without a sandbox.
    pub sandbox: Option<SandboxLauncher>,
    /// The most memory and processor it may use, when `sandbox` sets limits
    /// (`:help plugin-limits`).
    pub limits: Limits,
    /// Environment variables passed on top of
    /// [`ruvi_core::plugin_env::BASE_VARS`] (`[plugin.<name>] env`). Everything
    /// else in Ruvi's environment is withheld (`:help plugin-env`).
    pub env: Vec<String>,
    /// The user lets the plugin run without any sandbox
    /// (`allow_unsandboxed`, `:help plugin-sandbox`).
    pub allow_unsandboxed: bool,
    /// What to tell the user (once) when `sandbox` is `None` because the
    /// system has no plugin sandbox (`:help plugin-sandbox`).
    pub unsandboxed_warning: Option<String>,
    /// Merged global and per-project plugin configuration (`{}` when empty),
    /// sent in `initialize`.
    pub config: Value,
}

impl Default for Launch {
    fn default() -> Self {
        Self {
            name: String::new(),
            command: Vec::new(),
            cwd: PathBuf::new(),
            data_dir: PathBuf::new(),
            root: None,
            own_files: OwnFiles::default(),
            granted: Vec::new(),
            sites: None,
            service_socket: None,
            sandbox: None,
            limits: Limits::PLUGIN,
            env: Vec::new(),
            allow_unsandboxed: false,
            unsandboxed_warning: None,
            config: Value::Object(Map::new()),
        }
    }
}
