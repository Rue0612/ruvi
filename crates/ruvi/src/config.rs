//! XDG path resolution, 2-layer configuration, `trusted_roots.toml`, and `tracing` setup.
//!
//! - **Layer 1:** Baked-in defaults matching Rue's Neovim configuration.
//! - **Layer 2:** Optional TOML overrides from `~/.config/ruvi/config.toml`.
//! - **OS Boundary Hygiene:** XDG directories created with `0o700`; sensitive state
//!   files (`trusted_roots.toml`, `ruvi.log`) written with `0o600`.

use std::collections::BTreeSet;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use compact_str::CompactString;
use etcetera::{BaseStrategy, choose_base_strategy};
use ruvi_core::editor::{ListChars, WindowOptions};
use ruvi_core::packages::plugins::PluginSpec;
use ruvi_core::placement::WindowPlacement;
use ruvi_protocols::plugin_host::{HostOptions, RestartPolicy};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tracing_subscriber::EnvFilter;

/// Errors returned while resolving paths, reading/writing trusted roots, or initializing logs.
#[derive(Debug, Error)]
pub enum ConfigError {
    /// Failed to determine XDG base directories.
    #[error("failed to resolve XDG base directories: {0}")]
    Xdg(String),
    /// Filesystem I/O failure.
    #[error("configuration I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// TOML serialization failure.
    #[error("TOML serialization error: {0}")]
    TomlSerialize(#[from] toml::ser::Error),
    /// TOML deserialization failure.
    #[error("TOML parse error: {0}")]
    TomlDeserialize(#[from] toml::de::Error),
}

/// Resolved XDG directories used by Ruvi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XdgPaths {
    /// `~/.config/ruvi`
    pub config_dir: PathBuf,
    /// `~/.local/share/ruvi`
    pub data_dir: PathBuf,
    /// `~/.local/state/ruvi`
    pub state_dir: PathBuf,
}

impl XdgPaths {
    /// Resolves XDG directories for Ruvi via [`etcetera::choose_base_strategy`].
    pub fn resolve() -> Result<Self, ConfigError> {
        let strategy = choose_base_strategy().map_err(|e| ConfigError::Xdg(e.to_string()))?;
        let config_dir = strategy.config_dir().join("ruvi");
        let data_dir = strategy.data_dir().join("ruvi");
        let state_dir = strategy
            .state_dir()
            .unwrap_or_else(|| strategy.data_dir())
            .join("ruvi");
        Ok(Self {
            config_dir,
            data_dir,
            state_dir,
        })
    }

    /// Constructs [`XdgPaths`] from explicit root directories (useful for tests).
    #[must_use]
    pub const fn from_dirs(config_dir: PathBuf, data_dir: PathBuf, state_dir: PathBuf) -> Self {
        Self {
            config_dir,
            data_dir,
            state_dir,
        }
    }

    /// Path to `~/.config/ruvi/config.toml`.
    #[must_use]
    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("config.toml")
    }

    /// Path to `~/.config/ruvi/themes`.
    #[must_use]
    pub fn themes_dir(&self) -> PathBuf {
        self.config_dir.join("themes")
    }

    /// Path to `~/.local/share/ruvi/trusted_roots.toml`.
    #[must_use]
    pub fn trusted_roots_file(&self) -> PathBuf {
        self.data_dir.join("trusted_roots.toml")
    }

    /// Path to `~/.local/share/ruvi/grammars` (installed Tree-sitter grammar packages).
    #[must_use]
    pub fn grammars_dir(&self) -> PathBuf {
        self.data_dir.join("grammars")
    }

    /// Path to `~/.config/ruvi/grammars.toml` (user additions to the grammar catalog).
    #[must_use]
    pub fn grammar_catalog_file(&self) -> PathBuf {
        self.config_dir.join("grammars.toml")
    }

    /// Path to `~/.local/share/ruvi/servers` (language servers installed by Ruvi).
    #[must_use]
    pub fn servers_dir(&self) -> PathBuf {
        self.data_dir.join("servers")
    }

    /// Path to `~/.local/share/ruvi/plugins` (external plugins fetched by Ruvi).
    #[must_use]
    pub fn plugins_dir(&self) -> PathBuf {
        self.data_dir.join("plugins")
    }

    /// Directory an external plugin owns for its own state
    /// (`~/.local/share/ruvi/plugin-data/<name>`). It is separate from the
    /// plugin's source, so updating or reinstalling the plugin keeps it.
    #[must_use]
    pub fn plugin_data_dir(&self, name: &str) -> PathBuf {
        self.data_dir.join("plugin-data").join(name)
    }

    /// Path to `~/.config/ruvi/packages.lock` (exact versions of installed packages).
    #[must_use]
    pub fn lock_file(&self) -> PathBuf {
        self.config_dir.join("packages.lock")
    }

    /// Path of the file locked while packages are being changed.
    #[must_use]
    pub fn packages_guard_file(&self) -> PathBuf {
        self.data_dir.join(".packages.guard")
    }

    /// Path to `~/.config/ruvi/servers.toml` (user additions to the server catalog).
    #[must_use]
    pub fn server_catalog_file(&self) -> PathBuf {
        self.config_dir.join("servers.toml")
    }

    /// Path to `~/.local/state/ruvi/ruvi.log`.
    #[must_use]
    pub fn log_file(&self) -> PathBuf {
        self.state_dir.join("ruvi.log")
    }
}

/// Invisible-whitespace glyphs rendered when `list = true`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListCharsConfig {
    /// Tab representation (`"» "`).
    pub tab: String,
    /// Trailing space glyph (`'·'`).
    pub trail: char,
    /// Non-breaking space glyph (`'␣'`).
    pub nbsp: char,
}

impl Default for ListCharsConfig {
    fn default() -> Self {
        Self {
            tab: "» ".to_owned(),
            trail: '·',
            nbsp: '␣',
        }
    }
}

/// Tree-sitter grammar package settings (`[treesitter]` in `config.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TreesitterConfig {
    /// Grammars installed automatically when missing (`["rust"]`).
    pub ensure_installed: Vec<String>,
    /// Installed grammars to keep turned off (`[]`).
    pub disabled: Vec<String>,
}

impl Default for TreesitterConfig {
    fn default() -> Self {
        Self {
            ensure_installed: vec!["rust".to_owned()],
            disabled: Vec::new(),
        }
    }
}

/// Language servers Ruvi keeps installed (`[servers]` in `config.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServersConfig {
    /// Servers installed automatically when missing and not found in `$PATH` (`["rust_analyzer"]`).
    pub ensure_installed: Vec<String>,
}

impl Default for ServersConfig {
    fn default() -> Self {
        Self {
            ensure_installed: vec!["rust_analyzer".to_owned()],
        }
    }
}

/// Statusline layout name (`style` in `[statusline]`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StatuslineStyleName {
    /// Like `mini.statusline`: mode, git, file name, file info, search count, `LINE:COL`.
    #[default]
    Modern,
    /// One bar with the mode, file name and `row:col`.
    Classic,
}

impl From<StatuslineStyleName> for ruvi_core::statusline::StatuslineStyle {
    fn from(name: StatuslineStyleName) -> Self {
        match name {
            StatuslineStyleName::Modern => Self::Modern,
            StatuslineStyleName::Classic => Self::Classic,
        }
    }
}

/// Statusline settings (`[statusline]` in `config.toml`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StatuslineConfig {
    /// Layout: `"modern"` (default) or `"classic"`.
    pub style: StatuslineStyleName,
}

/// Gutter settings (`[statuscolumn]` in `config.toml`), like snacks.nvim's statuscolumn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StatuscolumnConfig {
    /// Show marks (`a`-`z`, `A`-`Z`) in the sign column on their lines (`true`).
    pub marks: bool,
    /// Mark open folds too (`▾`), not only closed ones (`▸`) (`true`).
    pub folds_open: bool,
}

impl Default for StatuscolumnConfig {
    fn default() -> Self {
        Self {
            marks: true,
            folds_open: true,
        }
    }
}

/// Language server progress window (`[lsp_progress]` in `config.toml`),
/// like fidget.nvim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LspProgressConfig {
    /// Show what language servers are busy with in the bottom-right corner (`true`).
    pub enabled: bool,
    /// How long finished work stays in the window, in milliseconds (`3000`).
    pub linger_ms: u64,
}

impl Default for LspProgressConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            linger_ms: 3000,
        }
    }
}

/// Ex command-line completion popup (`[cmdline_completion]` in `config.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CmdlineCompletionConfig {
    /// Show the live completion popup on the `:` line (`true`).
    pub enabled: bool,
    /// Most candidates listed (`200`).
    pub max_items: usize,
    /// Rows of the popup shown at once (`10`).
    pub visible_rows: usize,
    /// Characters typed on the line before the popup opens (`0`).
    pub min_chars: usize,
}

impl Default for CmdlineCompletionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_items: 200,
            visible_rows: 10,
            min_chars: 0,
        }
    }
}

/// How Ruvi runs external plugins (`[plugins]` in `config.toml`). Not to be
/// confused with `[[plugin]]`, which says which plugins to install.
///
/// Every default is the one in [`HostOptions::default`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginsConfig {
    /// Crashes inside `restart_window_ms` a plugin may have and still be
    /// restarted; one more turns it off until Ruvi restarts (`3`).
    pub max_restarts: u32,
    /// Crashes older than this many milliseconds no longer count (`60000`).
    pub restart_window_ms: u64,
    /// Wait after a plugin's first crash, in milliseconds; it doubles with
    /// each further crash (`500`).
    pub backoff_ms: u64,
    /// Longest wait between a crash and the next start, in milliseconds
    /// (`30000`).
    pub backoff_max_ms: u64,
    /// Time a plugin gets to answer `initialize`, in milliseconds (`10000`).
    pub startup_timeout_ms: u64,
    /// Time a plugin gets to shut down before it is killed, in milliseconds
    /// (`2000`).
    pub shutdown_timeout_ms: u64,
    /// Time a plugin gets to finish a command, in milliseconds (`30000`).
    pub request_timeout_ms: u64,
    /// Time Ruvi has to answer `packages/run`, which waits for the user and
    /// for the job, in milliseconds (`600000`).
    pub long_request_timeout_ms: u64,
    /// Largest message accepted from a plugin, in bytes (`8388608`).
    pub max_message_len: usize,
    /// Width of a floating plugin window that does not say its own, as a
    /// percentage of the screen (`60`).
    pub view_float_width: u8,
    /// Height of a floating plugin window, as a percentage (`70`).
    pub view_float_height: u8,
    /// Width of a plugin panel at the right edge, as a percentage (`40`).
    pub view_panel_width: u8,
    /// Height of a plugin panel at the bottom edge, as a percentage (`40`).
    pub view_panel_height: u8,
}

impl Default for PluginsConfig {
    fn default() -> Self {
        let host = HostOptions::default();
        let ms = |d: std::time::Duration| u64::try_from(d.as_millis()).unwrap_or(u64::MAX);
        Self {
            max_restarts: host.restart.max_restarts,
            restart_window_ms: ms(host.restart.window),
            backoff_ms: ms(host.restart.backoff_initial),
            backoff_max_ms: ms(host.restart.backoff_max),
            startup_timeout_ms: ms(host.startup_timeout),
            shutdown_timeout_ms: ms(host.shutdown_timeout),
            request_timeout_ms: ms(host.request_timeout),
            long_request_timeout_ms: ms(host.long_request_timeout),
            max_message_len: host.max_message_len,
            view_float_width: DEFAULT_VIEW_FLOAT_WIDTH,
            view_float_height: DEFAULT_VIEW_FLOAT_HEIGHT,
            view_panel_width: DEFAULT_VIEW_PANEL_WIDTH,
            view_panel_height: DEFAULT_VIEW_PANEL_HEIGHT,
        }
    }
}

/// Default `plugins.view_float_width` (percent of the screen).
const DEFAULT_VIEW_FLOAT_WIDTH: u8 = 60;
/// Default `plugins.view_float_height` (percent of the screen).
const DEFAULT_VIEW_FLOAT_HEIGHT: u8 = 70;
/// Default `plugins.view_panel_width` (percent of the screen).
const DEFAULT_VIEW_PANEL_WIDTH: u8 = 40;
/// Default `plugins.view_panel_height` (percent of the screen).
const DEFAULT_VIEW_PANEL_HEIGHT: u8 = 40;

impl PluginsConfig {
    /// The supervisor settings these options describe.
    #[must_use]
    pub fn host_options(&self) -> HostOptions {
        let ms = std::time::Duration::from_millis;
        HostOptions {
            restart: RestartPolicy {
                max_restarts: self.max_restarts,
                window: ms(self.restart_window_ms),
                backoff_initial: ms(self.backoff_ms),
                backoff_max: ms(self.backoff_max_ms),
            },
            startup_timeout: ms(self.startup_timeout_ms),
            shutdown_timeout: ms(self.shutdown_timeout_ms),
            request_timeout: ms(self.request_timeout_ms),
            long_request_timeout: ms(self.long_request_timeout_ms),
            max_message_len: self.max_message_len.max(1),
        }
    }
}

/// Textobject settings (`[textobjects]` in `config.toml`), like mini.ai.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextobjectsConfig {
    /// Use mini.ai textobjects (`a`/`i` search ahead, `an`/`il`, `g[`/`g]`,
    /// argument `a`, call `f`, tag `t`, quote `q`) (`true`). `false` keeps Vim's.
    pub ai: bool,
    /// Lines searched around the cursor (`500`).
    pub n_lines: usize,
}

impl Default for TextobjectsConfig {
    fn default() -> Self {
        Self {
            ai: true,
            n_lines: 500,
        }
    }
}

/// Surround settings (`[surround]` in `config.toml`), like mini.surround.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SurroundConfig {
    /// `sa` / `sd` / `sr` keys (`true`). `s` alone still substitutes.
    pub enabled: bool,
    /// Lines searched around the cursor by `sd` / `sr` (`20`).
    pub n_lines: usize,
}

impl Default for SurroundConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            n_lines: 20,
        }
    }
}

/// Indent guides (`[indent_guides]` in `config.toml`), like indent-blankline.nvim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IndentGuidesConfig {
    /// Draw `▎` guides on indent levels (`true`).
    pub enabled: bool,
    /// Highlight the tree-sitter scope around the cursor (`true`).
    pub scope: bool,
}

impl Default for IndentGuidesConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            scope: true,
        }
    }
}

/// Todo comment highlights (`[todo_comments]` in `config.toml`), like todo-comments.nvim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TodoCommentsConfig {
    /// Highlight `TODO:`, `FIXME:`, `NOTE:`, ... in comments (`true`).
    pub enabled: bool,
}

impl Default for TodoCommentsConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// What one `[keymaps]` entry does.
///
/// ```toml
/// [keymaps.normal]
/// "<leader>x" = "fold.toggle"                         # bind
/// "<leader>w" = { action = ":write", desc = "Save" }  # bind, with a description
/// "<C-z>" = false                                     # disable (also `""`)
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum KeymapValue {
    /// `false` disables the key; `true` is a mistake.
    Off(bool),
    /// An action name, a command id, or `":ex command"` (empty disables the key).
    Action(String),
    /// An action with the text which-key and `:help keymaps` show.
    Detailed {
        /// Action name, command id, or `":ex command"`.
        action: String,
        /// Description (the default key's text when left out).
        #[serde(default)]
        desc: Option<String>,
    },
}

/// Keys of one context: key notation to what it does.
pub type KeymapTable = std::collections::BTreeMap<String, KeymapValue>;

/// Key bindings (`[keymaps]` in `config.toml`): change, add or disable any key.
///
/// Each sub-table is a context: a mode (`normal`, `insert`, `visual`,
/// `command`, `operator_pending`, `select`), a popup (`file_tree`), or
/// `[keymaps.filetype.<ft>.<mode>]` for one filetype.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeymapsConfig {
    /// `[keymaps.filetype.<ft>.<mode>]` tables.
    #[serde(default)]
    pub filetype:
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, KeymapTable>>,
    /// `[keymaps.<context>]` tables.
    #[serde(flatten)]
    pub contexts: std::collections::BTreeMap<String, KeymapTable>,
}

/// Complete editor configuration (Layer 1 defaults + Layer 2 `config.toml` overrides).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RuviConfig {
    /// Leader key notation (`" "`).
    pub leader: String,
    /// Local leader key notation (`" "`).
    pub localleader: String,
    /// Enable Nerd Font icons (`true`).
    pub have_nerd_font: bool,
    /// Show absolute line numbers (`true`).
    pub number: bool,
    /// Show relative line numbers (`false`).
    pub relativenumber: bool,
    /// Enable mouse support (`true`, matching `mouse = "a"`).
    pub mouse: bool,
    /// Show mode indicator in command line (`false`).
    pub showmode: bool,
    /// Clipboard synchronization mode (`"unnamedplus"`).
    pub clipboard: String,
    /// Soft-wrap long lines (`true`).
    pub wrap: bool,
    /// Preserve indentation on wrapped continuation lines (`true`).
    pub breakindent: bool,
    /// Tabstop column width (`8`).
    pub tabstop: u8,
    /// Persist undo history across restarts (`true`).
    pub undofile: bool,
    /// Case-insensitive search by default (`true`).
    pub ignorecase: bool,
    /// Case-sensitive search when pattern contains uppercase (`true`).
    pub smartcase: bool,
    /// Signcolumn policy (`"yes"`).
    pub signcolumn: String,
    /// Show clickable fold markers (`▾` / `▸`) in the gutter (`true`).
    pub foldcolumn: bool,
    /// Show the key hints popup for multi-key commands, like which-key (`true`).
    pub which_key: bool,
    /// Flash yanked text for this many milliseconds, like `vim.hl.on_yank()` (`150`; `0` off).
    pub yank_highlight: u64,
    /// Close brackets and quotes as you type, like nvim-autopairs (`true`).
    pub autopairs: bool,
    /// Detect tabs vs spaces and the indent width on open, like guess-indent.nvim (`true`).
    pub guess_indent: bool,
    /// Tabline: `0` never, `1` only with 2+ tabs, `2` always (`1`, like Vim).
    pub showtabline: u8,
    /// Enable the built-in file tree (`\` key and `ruvi <dir>`) (`true`).
    pub file_tree: bool,
    /// Tell installed language servers about the open files (`true`).
    pub lsp: bool,
    /// Command for `<leader>tt`; `{dir}` is the current file's directory (empty turns the key off).
    pub external_terminal: Vec<String>,
    /// Idle update delay in milliseconds (`250`).
    pub updatetime: u64,
    /// Mapped key-sequence timeout in milliseconds (`300`).
    pub timeoutlen: u64,
    /// Open vertical splits to the right (`true`).
    pub splitright: bool,
    /// Open horizontal splits below (`true`).
    pub splitbelow: bool,
    /// Render invisible whitespace characters (`true`).
    pub list: bool,
    /// Glyphs used when `list = true`.
    pub listchars: ListCharsConfig,
    /// Initial fold level (`99`).
    pub foldlevel: u16,
    /// Initial fold level when opening a buffer (`99`).
    pub foldlevelstart: u16,
    /// Live `:s` preview mode (`"split"`).
    pub inccommand: String,
    /// Highlight the visual row containing the cursor (`true`).
    pub cursorline: bool,
    /// Minimum screen lines kept above/below cursor (`10`).
    pub scrolloff: u16,
    /// Prompt before discarding dirty buffers (`true`).
    pub confirm: bool,
    /// Automatically reload externally modified clean buffers (`true`).
    pub autoread: bool,
    /// Active theme name (`"catppuccin-mocha"`).
    pub theme: String,
    /// Use `Color::Reset` for transparent terminal backgrounds (`true`).
    pub transparent_background: bool,
    /// Tree-sitter grammar packages (`[treesitter]`).
    pub treesitter: TreesitterConfig,
    /// Language servers kept installed (`[servers]`).
    pub servers: ServersConfig,
    /// External plugins (`[[plugin]]`: `name`, `url`, full commit `rev`).
    pub plugin: Vec<PluginSpec>,
    /// How external plugins run: restarts, timeouts, limits (`[plugins]`).
    pub plugins: PluginsConfig,
    /// Statusline layout (`[statusline]`).
    pub statusline: StatuslineConfig,
    /// Gutter marks and fold markers (`[statuscolumn]`).
    pub statuscolumn: StatuscolumnConfig,
    /// Ex command-line completion popup (`[cmdline_completion]`).
    pub cmdline_completion: CmdlineCompletionConfig,
    /// Language server progress window (`[lsp_progress]`).
    pub lsp_progress: LspProgressConfig,
    /// Textobjects (`[textobjects]`).
    pub textobjects: TextobjectsConfig,
    /// Surround keys (`[surround]`).
    pub surround: SurroundConfig,
    /// Indent guides (`[indent_guides]`).
    pub indent_guides: IndentGuidesConfig,
    /// Todo comment highlights (`[todo_comments]`).
    pub todo_comments: TodoCommentsConfig,
    /// Key bindings (`[keymaps]`).
    pub keymaps: KeymapsConfig,
    /// Where new windows open (`[windows]`): in a new tab by default.
    pub windows: WindowPlacement,
}

impl Default for RuviConfig {
    fn default() -> Self {
        Self {
            leader: " ".to_owned(),
            localleader: " ".to_owned(),
            have_nerd_font: true,
            number: true,
            relativenumber: false,
            mouse: true,
            showmode: false,
            clipboard: "unnamedplus".to_owned(),
            wrap: true,
            breakindent: true,
            tabstop: 8,
            undofile: true,
            ignorecase: true,
            smartcase: true,
            signcolumn: "yes".to_owned(),
            foldcolumn: true,
            which_key: true,
            yank_highlight: 150,
            autopairs: true,
            guess_indent: true,
            file_tree: true,
            lsp: true,
            external_terminal: vec![
                "alacritty".to_owned(),
                "--working-directory={dir}".to_owned(),
            ],
            showtabline: 1,
            updatetime: 250,
            timeoutlen: 300,
            splitright: true,
            splitbelow: true,
            list: true,
            listchars: ListCharsConfig::default(),
            foldlevel: 99,
            foldlevelstart: 99,
            inccommand: "split".to_owned(),
            cursorline: true,
            scrolloff: 10,
            confirm: true,
            autoread: true,
            theme: "catppuccin-mocha".to_owned(),
            transparent_background: true,
            treesitter: TreesitterConfig::default(),
            servers: ServersConfig::default(),
            plugin: Vec::new(),
            plugins: PluginsConfig::default(),
            statusline: StatuslineConfig::default(),
            statuscolumn: StatuscolumnConfig::default(),
            cmdline_completion: CmdlineCompletionConfig::default(),
            lsp_progress: LspProgressConfig::default(),
            textobjects: TextobjectsConfig::default(),
            surround: SurroundConfig::default(),
            indent_guides: IndentGuidesConfig::default(),
            todo_comments: TodoCommentsConfig::default(),
            keymaps: KeymapsConfig::default(),
            windows: WindowPlacement::default(),
        }
    }
}

impl RuviConfig {
    /// Loads configuration from `paths.config_file()`, falling back safely to Layer 1
    /// defaults when missing or malformed.
    #[must_use]
    pub fn load(paths: &XdgPaths) -> Self {
        let path = paths.config_file();
        let (cfg, warning) = Self::load_from_path(&path);
        if let Some(msg) = warning {
            tracing::warn!(path = %path.display(), "{msg}");
        }
        cfg
    }

    /// Loads configuration from `path`, returning `(config, optional_warning)`.
    ///
    /// A missing file produces `(RuviConfig::default(), None)`. Malformed TOML or I/O
    /// errors return `(RuviConfig::default(), Some(reason))`.
    #[must_use]
    pub fn load_from_path(path: &Path) -> (Self, Option<String>) {
        let raw = match fs::read_to_string(path) {
            Ok(s) => s,
            Err(err) if err.kind() == ErrorKind::NotFound => {
                return (Self::default(), None);
            }
            Err(err) => {
                return (
                    Self::default(),
                    Some(format!("failed to read config.toml: {err}")),
                );
            }
        };

        match toml::from_str::<Self>(&raw) {
            Ok(cfg) => (cfg, None),
            Err(err) => (
                Self::default(),
                Some(format!("malformed config.toml (using defaults): {err}")),
            ),
        }
    }

    /// Converts editor display options into [`WindowOptions`].
    #[must_use]
    pub fn to_window_options(&self) -> WindowOptions {
        WindowOptions {
            number: self.number,
            relativenumber: self.relativenumber,
            wrap: self.wrap,
            breakindent: self.breakindent,
            tabstop: self.tabstop.max(1),
            list: self.list,
            listchars: ListChars {
                tab: CompactString::new(&self.listchars.tab),
                trail: self.listchars.trail,
                nbsp: self.listchars.nbsp,
            },
            cursorline: self.cursorline,
            signcolumn: !self.signcolumn.eq_ignore_ascii_case("no"),
            foldcolumn: self.foldcolumn,
            fold_open_markers: self.statuscolumn.folds_open,
            mark_signs: self.statuscolumn.marks,
            indent_guides: self.indent_guides.enabled,
            indent_scope: self.indent_guides.enabled && self.indent_guides.scope,
            todo_comments: self.todo_comments.enabled,
            scrolloff: self.scrolloff,
        }
    }

    /// The `leader` and `localleader` keys (a value that is not one key falls back to the default).
    #[must_use]
    pub fn leaders(&self) -> ruvi_modal::Leaders {
        let parse =
            |notation: &str, fallback: ruvi_modal::KeyPress| match ruvi_modal::KeySequence::parse(
                notation,
            )
            .map(|s| s.0)
            {
                Ok(keys) if keys.len() == 1 => keys[0],
                _ => {
                    tracing::warn!(%notation, "leader must be one key; using the default");
                    fallback
                }
            };
        let defaults = ruvi_modal::Leaders::DEFAULT;
        ruvi_modal::Leaders {
            leader: parse(&self.leader, defaults.leader),
            localleader: parse(&self.localleader, defaults.localleader),
        }
    }

    /// Returns `timeoutlen` as a [`Duration`].
    #[must_use]
    pub const fn timeoutlen_duration(&self) -> Duration {
        Duration::from_millis(self.timeoutlen)
    }

    /// Converts search-related config fields into [`ruvi_modal::SearchOptions`].
    #[must_use]
    pub const fn to_search_options(&self) -> ruvi_modal::SearchOptions {
        ruvi_modal::SearchOptions {
            ignorecase: self.ignorecase,
            smartcase: self.smartcase,
            wrapscan: true,
            hlsearch: true,
        }
    }

    /// Converts `inccommand` string into [`ruvi_modal::IncCommandMode`].
    #[must_use]
    pub fn inccommand_mode(&self) -> ruvi_modal::IncCommandMode {
        if self.inccommand.eq_ignore_ascii_case("nosplit") || self.inccommand.is_empty() {
            ruvi_modal::IncCommandMode::NoSplit
        } else {
            ruvi_modal::IncCommandMode::Split
        }
    }
}

/// Persisted list of workspace directories trusted by the user (`trusted_roots.toml`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrustedRoots {
    /// Canonicalized or normalized directory roots marked as trusted.
    pub roots: BTreeSet<PathBuf>,
}

impl TrustedRoots {
    /// Loads `trusted_roots.toml` from `path`, returning an empty set if missing.
    pub fn load_from_path(path: &Path) -> Result<Self, ConfigError> {
        match fs::read_to_string(path) {
            Ok(raw) => Ok(toml::from_str(&raw)?),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(ConfigError::Io(err)),
        }
    }

    /// Loads `trusted_roots.toml` using [`XdgPaths::trusted_roots_file`], logging and
    /// falling back to empty on parse/read errors.
    #[must_use]
    pub fn load_or_default(paths: &XdgPaths) -> Self {
        let path = paths.trusted_roots_file();
        match Self::load_from_path(&path) {
            Ok(roots) => roots,
            Err(err) => {
                tracing::warn!(path = %path.display(), "failed to load trusted_roots.toml: {err}");
                Self::default()
            }
        }
    }

    /// Saves `self` atomically/securely to `path` with `0o700` parent dir and `0o600` file mode.
    pub fn save_to_path(&self, path: &Path) -> Result<(), ConfigError> {
        let serialized = toml::to_string_pretty(self)?;
        write_secure_file(path, serialized.as_bytes())?;
        Ok(())
    }

    /// Marks `root` as trusted (canonicalizing when the path exists).
    pub fn trust(&mut self, root: &Path) {
        self.roots.insert(normalize_trust_path(root));
    }

    /// Returns `true` if `candidate` equals or lies beneath a trusted root.
    #[must_use]
    pub fn is_trusted(&self, candidate: &Path) -> bool {
        let target = normalize_trust_path(candidate);
        self.roots.iter().any(|root| target.starts_with(root))
    }
}

/// Creates `dir` and any missing parent directories with `0o700` permissions on Unix.
pub fn ensure_secure_dir(dir: &Path) -> Result<(), std::io::Error> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)
}

/// Writes `bytes` to `path`, creating parent dirs (`0o700`) and file mode (`0o600`).
pub fn write_secure_file(path: &Path, bytes: &[u8]) -> Result<(), std::io::Error> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        ensure_secure_dir(parent)?;
    }

    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }

    let mut file = opts.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(bytes)?;
    file.flush()?;
    Ok(())
}

/// Initializes `tracing` logging to `paths.log_file()` (`~/.local/state/ruvi/ruvi.log`).
///
/// Logs never write to `stderr` so the active TUI terminal surface is never corrupted.
pub fn init_tracing(paths: &XdgPaths) -> Result<(), ConfigError> {
    init_tracing_to_path(&paths.log_file())
}

/// Initializes `tracing` logging to a specific `log_path` (`0o700` dir, `0o600` file).
///
/// Controlled by `RUVI_LOG` (defaulting to `warn`). Safe to call repeatedly: if a global
/// subscriber is already installed, returns `Ok(())`.
pub fn init_tracing_to_path(log_path: &Path) -> Result<(), ConfigError> {
    if let Some(parent) = log_path.parent()
        && !parent.as_os_str().is_empty()
    {
        ensure_secure_dir(parent)?;
    }

    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = opts.open(log_path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }

    let filter = EnvFilter::try_from_env("RUVI_LOG").unwrap_or_else(|_| EnvFilter::new("warn"));

    let _ = tracing_subscriber::fmt()
        .with_writer(Mutex::new(file))
        .with_ansi(false)
        .with_env_filter(filter)
        .try_init();

    Ok(())
}

fn normalize_trust_path(path: &Path) -> PathBuf {
    if let Ok(canon) = fs::canonicalize(path) {
        return canon;
    }
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(comp.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn packages_run_gets_its_own_longer_timeout() {
        let cfg = PluginsConfig::default();
        assert_eq!(cfg.long_request_timeout_ms, 600_000);
        let host = cfg.host_options();
        assert!(host.long_request_timeout > host.request_timeout);
        let custom = PluginsConfig {
            long_request_timeout_ms: 1234,
            ..PluginsConfig::default()
        };
        assert_eq!(
            custom.host_options().long_request_timeout,
            std::time::Duration::from_millis(1234)
        );
    }

    #[test]
    fn layer1_defaults_match_rue_nvim_config() {
        let cfg = RuviConfig::default();
        assert_eq!(cfg.leader, " ");
        assert_eq!(cfg.localleader, " ");
        assert!(cfg.have_nerd_font);
        assert!(cfg.number);
        assert!(!cfg.relativenumber);
        assert!(cfg.mouse);
        assert!(!cfg.showmode);
        assert_eq!(cfg.clipboard, "unnamedplus");
        assert!(cfg.wrap);
        assert!(cfg.breakindent);
        assert_eq!(cfg.tabstop, 8);
        assert!(cfg.undofile);
        assert!(cfg.ignorecase);
        assert!(cfg.smartcase);
        assert_eq!(cfg.signcolumn, "yes");
        assert_eq!(cfg.updatetime, 250);
        assert_eq!(cfg.timeoutlen, 300);
        assert!(cfg.splitright);
        assert!(cfg.splitbelow);
        assert!(cfg.list);
        assert_eq!(cfg.listchars.tab, "» ");
        assert_eq!(cfg.listchars.trail, '·');
        assert_eq!(cfg.listchars.nbsp, '␣');
        assert_eq!(cfg.foldlevel, 99);
        assert_eq!(cfg.foldlevelstart, 99);
        assert_eq!(cfg.inccommand, "split");
        assert!(cfg.cursorline);
        assert_eq!(cfg.scrolloff, 10);
        assert!(cfg.confirm);
        assert!(cfg.autoread);
        assert_eq!(cfg.theme, "catppuccin-mocha");
        assert!(cfg.transparent_background);
        assert!(cfg.which_key);
        assert!(cfg.file_tree);
        assert!(cfg.lsp);
        assert_eq!(
            cfg.external_terminal,
            ["alacritty", "--working-directory={dir}"]
        );
        assert_eq!(cfg.showtabline, 1);
        assert_eq!(cfg.statusline.style, StatuslineStyleName::Modern);

        let wopts = cfg.to_window_options();
        // Ruvi's own addition: clickable fold markers (core default is off).
        assert_eq!(
            wopts,
            WindowOptions {
                foldcolumn: true,
                mark_signs: true,
                indent_guides: true,
                indent_scope: true,
                todo_comments: true,
                ..WindowOptions::default()
            }
        );
    }

    #[test]
    fn layer2_partial_override_and_malformed_fallback() {
        let dir = tempdir().unwrap();
        let missing = dir.path().join("missing.toml");
        let (cfg_missing, warn_missing) = RuviConfig::load_from_path(&missing);
        assert_eq!(cfg_missing, RuviConfig::default());
        assert!(warn_missing.is_none());

        let partial = dir.path().join("config.toml");
        fs::write(
            &partial,
            r#"
relativenumber = true
timeoutlen = 450
transparent_background = false
file_tree = false
lsp = false
showtabline = 2
yank_highlight = 0
autopairs = false
guess_indent = false

[statusline]
style = "classic"

[textobjects]
n_lines = 50

[surround]
enabled = false

[indent_guides]
enabled = false

[todo_comments]
enabled = false

[cmdline_completion]
enabled = false
visible_rows = 5

[lsp_progress]
linger_ms = 500
"#,
        )
        .unwrap();
        let (cfg_override, warn_ok) = RuviConfig::load_from_path(&partial);
        assert!(warn_ok.is_none());
        assert!(cfg_override.relativenumber);
        assert_eq!(cfg_override.timeoutlen, 450);
        assert!(!cfg_override.transparent_background);
        assert!(!cfg_override.file_tree);
        assert!(!cfg_override.lsp);
        assert_eq!(cfg_override.showtabline, 2);
        assert_eq!(cfg_override.yank_highlight, 0);
        assert!(!cfg_override.autopairs);
        assert!(!cfg_override.guess_indent);
        assert_eq!(cfg_override.statusline.style, StatuslineStyleName::Classic);
        assert!(cfg_override.textobjects.ai);
        assert_eq!(cfg_override.textobjects.n_lines, 50);
        assert!(!cfg_override.cmdline_completion.enabled);
        assert_eq!(cfg_override.cmdline_completion.visible_rows, 5);
        assert_eq!(cfg_override.cmdline_completion.max_items, 200);
        assert!(cfg_override.lsp_progress.enabled);
        assert_eq!(cfg_override.lsp_progress.linger_ms, 500);
        assert!(!cfg_override.surround.enabled);
        assert!(!cfg_override.indent_guides.enabled);
        assert!(!cfg_override.todo_comments.enabled);
        assert_eq!(cfg_override.surround.n_lines, 20);
        assert!(cfg_override.number);
        assert_eq!(cfg_override.scrolloff, 10);

        let broken = dir.path().join("broken.toml");
        fs::write(&broken, "number = [unclosed").unwrap();
        let (cfg_broken, warn_broken) = RuviConfig::load_from_path(&broken);
        assert_eq!(cfg_broken, RuviConfig::default());
        assert!(warn_broken.is_some());
    }

    #[test]
    fn trusted_roots_roundtrip_and_permissions() {
        let dir = tempdir().unwrap();
        let data_dir = dir.path().join("ruvi_data");
        let trust_file = data_dir.join("trusted_roots.toml");

        let workspace = dir.path().join("repo");
        let nested = workspace.join("crates/ruvi");
        fs::create_dir_all(&nested).unwrap();

        let mut roots = TrustedRoots::default();
        assert!(!roots.is_trusted(&nested));
        roots.trust(&workspace);
        assert!(roots.is_trusted(&workspace));
        assert!(roots.is_trusted(&nested));

        roots.save_to_path(&trust_file).unwrap();
        let reloaded = TrustedRoots::load_from_path(&trust_file).unwrap();
        assert!(reloaded.is_trusted(&nested));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir_mode = fs::metadata(&data_dir).unwrap().permissions().mode() & 0o777;
            let file_mode = fs::metadata(&trust_file).unwrap().permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);
            assert_eq!(file_mode, 0o600);
        }
    }

    #[test]
    fn tracing_log_file_permissions() {
        let dir = tempdir().unwrap();
        let state_dir = dir.path().join("state");
        let log_file = state_dir.join("ruvi.log");

        init_tracing_to_path(&log_file).unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir_mode = fs::metadata(&state_dir).unwrap().permissions().mode() & 0o777;
            let file_mode = fs::metadata(&log_file).unwrap().permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);
            assert_eq!(file_mode, 0o600);
        }
    }

    /// `[windows]` parses per-kind overrides; unset kinds follow `open`.
    #[test]
    fn windows_section_parses_overrides() {
        use ruvi_core::placement::{WindowKind, WindowOpen};
        let cfg: RuviConfig =
            toml::from_str("[windows]\nopen = \"split\"\nlists = \"tab\"\n").unwrap();
        assert_eq!(cfg.windows.mode_for(WindowKind::Split), WindowOpen::Split);
        assert_eq!(cfg.windows.mode_for(WindowKind::List), WindowOpen::Tab);
        // The default keeps one window on screen.
        let default = RuviConfig::default().windows;
        assert_eq!(default.mode_for(WindowKind::Help), WindowOpen::Tab);
        assert_eq!(default.mode_for(WindowKind::Diff), WindowOpen::Split);
    }
}
