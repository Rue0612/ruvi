//! XDG path resolution, 2-layer configuration, `trusted_roots.toml`, and `tracing` setup.
//!
//! - **Layer 1:** Baked-in defaults matching Rue's Neovim configuration.
//! - **Layer 2:** Optional TOML overrides from `~/.config/ruvi/config.toml`.
//! - **OS Boundary Hygiene:** XDG directories created with `0o700`; sensitive state
//!   files (`trusted_roots.toml`, `ruvi.log`) written with `0o600`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use compact_str::CompactString;
use etcetera::{BaseStrategy, choose_base_strategy};
use ruvi_core::buffer::BufferOptions;
use ruvi_core::editor::{ListChars, WindowOptions};
use ruvi_core::packages::plugins::PluginSpec;
use ruvi_core::placement::WindowPlacement;
use ruvi_core::project::{holds_home, repository_root};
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
        self.plugin_data_root().join(name)
    }

    /// Directory with every plugin's own directory. Plugins write here
    /// freely, so nothing in it runs outside the sandbox.
    #[must_use]
    pub fn plugin_data_root(&self) -> PathBuf {
        self.data_dir.join("plugin-data")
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

/// The minimap full-screen code in the map tab starts with
/// (`default_minimap`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DefaultMinimap {
    /// The map of the level the user is in.
    #[default]
    CurrentLevel,
    /// The whole flow's map.
    WholeMap,
}

/// The default `chat_block_max_height`: half the chat's height.
pub const DEFAULT_CHAT_BLOCK_MAX_HEIGHT: f64 = 0.5;

/// How j and k move in a plugin's chat (`chat_move`, decision 0032).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatMoveName {
    /// A block that fits in `chat_block_max_height` is one step; a taller
    /// one is walked line by line.
    #[default]
    Mixed,
    /// Always one block.
    Block,
    /// Always one line.
    Line,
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

/// Longest wait for a language server's formatting before saving as is,
/// in milliseconds (like conform.nvim's `timeout_ms`).
const DEFAULT_FORMAT_TIMEOUT_MS: u64 = 500;

/// Filetypes that are not formatted on save (like Rue's conform setup).
const DEFAULT_FORMAT_SKIP_FILETYPES: [&str; 2] = ["c", "cpp"];

/// Formatting through language servers (`[format]` in `config.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FormatConfig {
    /// Format a buffer before it is written (`true`).
    pub on_save: bool,
    /// Longest wait for the server before saving without formatting, in milliseconds (`500`).
    pub timeout_ms: u64,
    /// Filetypes never formatted on save (`["c", "cpp"]`); `<leader>f` still formats them.
    pub skip_filetypes: Vec<String>,
}

impl Default for FormatConfig {
    fn default() -> Self {
        Self {
            on_save: true,
            timeout_ms: DEFAULT_FORMAT_TIMEOUT_MS,
            skip_filetypes: DEFAULT_FORMAT_SKIP_FILETYPES
                .iter()
                .map(|ft| (*ft).to_owned())
                .collect(),
        }
    }
}

/// Rows of the completion menu shown at once.
const DEFAULT_COMPLETION_ROWS: usize = 10;

/// Characters of a word typed before the completion menu opens by itself.
const DEFAULT_COMPLETION_MIN_CHARS: usize = 1;

/// Completion menu in Insert mode (`[completion]` in `config.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompletionConfig {
    /// Ask the language servers for completions while typing (`true`).
    pub enabled: bool,
    /// Rows of the menu shown at once (`10`).
    pub max_items: usize,
    /// Characters of a word typed before the menu opens by itself (`1`);
    /// `<C-space>` and `.` open it at any time.
    pub min_chars: usize,
}

impl Default for CompletionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_items: DEFAULT_COMPLETION_ROWS,
            min_chars: DEFAULT_COMPLETION_MIN_CHARS,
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

/// How Ruvi runs external plugins (`[plugin_host]` in `config.toml`): restarts,
/// timeouts and the size of plugin windows (decision 0023). The plugins
/// themselves are `[plugin.<name>]` tables ([`RuviConfig::plugin`]).
///
/// Every default is the one in [`HostOptions::default`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PluginHostConfig {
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

impl Default for PluginHostConfig {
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

/// Default `plugin_host.view_float_width` (percent of the screen).
const DEFAULT_VIEW_FLOAT_WIDTH: u8 = 60;
/// Default `plugin_host.view_float_height` (percent of the screen).
const DEFAULT_VIEW_FLOAT_HEIGHT: u8 = 70;
/// Default `plugin_host.view_panel_width` (percent of the screen).
const DEFAULT_VIEW_PANEL_WIDTH: u8 = 40;
/// Default `plugin_host.view_panel_height` (percent of the screen).
const DEFAULT_VIEW_PANEL_HEIGHT: u8 = 40;

impl PluginHostConfig {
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RuviConfig {
    /// Format version of the file (decision 0026). A file without it is
    /// version 1; loading migrates an older file to
    /// [`version::CURRENT_CONFIG_VERSION`], the value of the defaults.
    #[serde(default = "version::first_config_version")]
    pub config_version: u32,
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
    /// Indent with spaces instead of tabs in new buffers (`true`).
    pub expandtab: bool,
    /// Columns per indent level in new buffers (`4`; `0` follows `tabstop`).
    pub shiftwidth: u8,
    /// Keep recovery copies of unsaved changes (`true`).
    pub swapfile: bool,
    /// Case-insensitive search by default (`true`).
    pub ignorecase: bool,
    /// Case-sensitive search when pattern contains uppercase (`true`).
    pub smartcase: bool,
    /// Highlight every match of the last search (`true`).
    pub hlsearch: bool,
    /// Searches wrap around the end of the buffer (`true`).
    pub wrapscan: bool,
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
    /// Which tabs show a close button after the label (`"hover"`).
    pub tab_close_button: TabCloseButtonName,
    /// Close button icon; empty picks one from `have_nerd_font` (`""`).
    pub tab_close_icon: String,
    /// Blank columns between a tab's label and its close button (`2`).
    pub tab_close_padding: u16,
    /// Type the word `preview` on the preview tab, then erase it (`true`).
    pub tab_preview_animation: bool,
    /// Milliseconds the typed word stays before it is erased (`2000`).
    pub tab_preview_hold: u64,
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
    /// Milliseconds without a key before a question that opens by itself takes one (`500`).
    pub question_delay: u64,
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
    /// The widest a paragraph gets, in cells (`80`).
    pub textwidth: u16,
    /// The minimap full-screen code in the map tab starts with (`"current_level"`).
    pub default_minimap: DefaultMinimap,
    /// How many minimaps show at once over full-screen code (`1`; `0` none).
    pub max_minimaps: u8,
    /// How j and k move in a plugin's chat (`"mixed"`).
    pub chat_move: ChatMoveName,
    /// The tallest block j and k skip in one step with `"mixed"`, as a
    /// share of the chat's height (`0.5`).
    pub chat_block_max_height: f64,
    /// Prompt before discarding dirty buffers (`true`).
    pub confirm: bool,
    /// Automatically reload externally modified clean buffers (`true`).
    pub autoread: bool,
    /// Active theme name (`"catppuccin-mocha"`).
    pub theme: String,
    /// Plugin that draws the home screen when Ruvi starts without a file
    /// (`""`: none; the shipped config sets `"ruvi-home"`).
    pub home: String,
    /// Use `Color::Reset` for transparent terminal backgrounds (`true`).
    pub transparent_background: bool,
    /// Tree-sitter grammar packages (`[treesitter]`).
    pub treesitter: TreesitterConfig,
    /// Language servers kept installed (`[servers]`).
    pub servers: ServersConfig,
    /// The plugins to install, one `[plugin.<name>]` table each. The name is
    /// the table key, so `name` is not written inside (decision 0023).
    pub plugin: BTreeMap<String, PluginSpec>,
    /// How Ruvi runs plugins (`[plugin_host]`).
    pub plugin_host: PluginHostConfig,
    /// Statusline layout (`[statusline]`).
    pub statusline: StatuslineConfig,
    /// Gutter marks and fold markers (`[statuscolumn]`).
    pub statuscolumn: StatuscolumnConfig,
    /// Ex command-line completion popup (`[cmdline_completion]`).
    pub cmdline_completion: CmdlineCompletionConfig,
    /// What is remembered between sessions (`[history]`).
    pub history: history::HistoryConfig,
    /// Language server progress window (`[lsp_progress]`).
    pub lsp_progress: LspProgressConfig,
    /// Formatting through language servers (`[format]`).
    pub format: FormatConfig,
    /// Completion menu in Insert mode (`[completion]`).
    pub completion: CompletionConfig,
    /// Textobjects (`[textobjects]`).
    pub textobjects: TextobjectsConfig,
    /// Surround keys (`[surround]`).
    pub surround: SurroundConfig,
    /// Indent guides (`[indent_guides]`).
    pub indent_guides: IndentGuidesConfig,
    /// Todo comment highlights (`[todo_comments]`).
    pub todo_comments: TodoCommentsConfig,
    /// Git signs (`[git_signs]`).
    pub git_signs: GitSignsConfig,
    /// Key bindings (`[keymaps]`).
    pub keymaps: KeymapsConfig,
    /// Where new windows open (`[windows]`): in a new tab by default.
    pub windows: WindowPlacement,
}

impl Default for RuviConfig {
    fn default() -> Self {
        Self {
            config_version: version::CURRENT_CONFIG_VERSION,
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
            history: history::HistoryConfig::default(),
            swapfile: true,
            ignorecase: true,
            smartcase: true,
            hlsearch: true,
            wrapscan: true,
            expandtab: BufferOptions::default().expandtab,
            shiftwidth: BufferOptions::default().shiftwidth,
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
            tab_close_button: TabCloseButtonName::Hover,
            tab_close_icon: String::new(),
            tab_close_padding: ruvi_core::editor::TAB_CLOSE_DEFAULT_PADDING,
            tab_preview_animation: true,
            tab_preview_hold: 2000,
            updatetime: 250,
            timeoutlen: 300,
            question_delay: 500,
            splitright: true,
            splitbelow: true,
            list: true,
            listchars: ListCharsConfig::default(),
            foldlevel: 99,
            foldlevelstart: 99,
            inccommand: "split".to_owned(),
            cursorline: true,
            scrolloff: 10,
            textwidth: 80,
            default_minimap: DefaultMinimap::CurrentLevel,
            max_minimaps: 1,
            chat_move: ChatMoveName::Mixed,
            chat_block_max_height: DEFAULT_CHAT_BLOCK_MAX_HEIGHT,
            confirm: true,
            autoread: true,
            theme: "catppuccin-mocha".to_owned(),
            home: String::new(),
            transparent_background: true,
            treesitter: TreesitterConfig::default(),
            servers: ServersConfig::default(),
            plugin: BTreeMap::new(),
            plugin_host: PluginHostConfig::default(),
            statusline: StatuslineConfig::default(),
            statuscolumn: StatuscolumnConfig::default(),
            cmdline_completion: CmdlineCompletionConfig::default(),
            lsp_progress: LspProgressConfig::default(),
            format: FormatConfig::default(),
            completion: CompletionConfig::default(),
            textobjects: TextobjectsConfig::default(),
            surround: SurroundConfig::default(),
            indent_guides: IndentGuidesConfig::default(),
            todo_comments: TodoCommentsConfig::default(),
            git_signs: GitSignsConfig::default(),
            keymaps: KeymapsConfig::default(),
            windows: WindowPlacement::default(),
        }
    }
}

impl RuviConfig {
    /// Every declared external plugin, sorted by name, the name taken from
    /// the `[plugin.<name>]` header. Not validated; see
    /// `packages::config_problems`.
    #[must_use]
    pub fn plugin_specs(&self) -> Vec<PluginSpec> {
        // A `name` inside the table that disagrees with the header is an
        // error (reported by `config_problems`); that entry is left out.
        self.plugin
            .iter()
            .filter(|(key, spec)| spec.name.is_empty() || spec.name == **key)
            .map(|(key, spec)| PluginSpec {
                name: key.clone(),
                ..spec.clone()
            })
            .collect()
    }

    /// Declares `specs` as `[plugin.<name>]` entries (tests).
    #[cfg(test)]
    pub(crate) fn with_plugins(mut self, specs: Vec<PluginSpec>) -> Self {
        for spec in specs {
            let name = spec.name.clone();
            self.plugin.insert(name, spec);
        }
        self
    }

    /// Loads configuration from `path`, returning `(config, optional_warning)`.
    ///
    /// A missing file produces the shipped config (`(shipped_config(), None)`,
    /// decision 0019). Invalid TOML or an I/O error returns
    /// `(RuviConfig::default(), Some(reason))`; a section with a bad value is
    /// dropped and the valid sections stay (see [`report::recover`]). A file
    /// at an older `config_version` is migrated and rewritten first, and one
    /// newer than this Ruvi is not read (see [`version`]).
    #[must_use]
    pub fn load_from_path(path: &Path) -> (Self, Option<String>) {
        let raw = match fs::read_to_string(path) {
            Ok(s) => s,
            Err(err) if err.kind() == ErrorKind::NotFound => {
                return (shipped::shipped_config(), None);
            }
            Err(err) => {
                return (
                    Self::default(),
                    Some(format!("failed to read config.toml: {err}")),
                );
            }
        };

        // The common case parses once: a file already at the current
        // version. Anything else goes through the migrators (decision 0026).
        match toml::from_str::<Self>(&raw) {
            Ok(cfg) if cfg.config_version == version::CURRENT_CONFIG_VERSION => (cfg, None),
            _ => version::load_other_version(path, &raw),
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
            git_style: self.git_signs.style(),
            scrolloff: self.scrolloff,
            textwidth: self.textwidth,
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

    /// Returns `question_delay` as a [`Duration`].
    #[must_use]
    pub const fn question_delay(&self) -> Duration {
        Duration::from_millis(self.question_delay)
    }

    /// Converts search-related config fields into [`ruvi_modal::SearchOptions`].
    #[must_use]
    pub const fn to_search_options(&self) -> ruvi_modal::SearchOptions {
        ruvi_modal::SearchOptions {
            ignorecase: self.ignorecase,
            smartcase: self.smartcase,
            wrapscan: self.wrapscan,
            hlsearch: self.hlsearch,
        }
    }

    /// Gives a new buffer the `expandtab` and `shiftwidth` defaults; an
    /// `.editorconfig` or the indent guess may still change them per file.
    pub const fn apply_indent_defaults(&self, options: &mut BufferOptions) {
        options.expandtab = self.expandtab;
        options.shiftwidth = self.shiftwidth;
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

    /// Returns `true` if `candidate` is a trusted root, or lies beneath one
    /// in the same git repository. Another repository inside it, or a folder
    /// beneath a root outside git, came from somewhere else and needs its own
    /// answer. The home directory (or one above it) covers only itself, even
    /// with a `.git` of dotfiles.
    #[must_use]
    pub fn is_trusted(&self, candidate: &Path) -> bool {
        self.is_trusted_with_home(candidate, etcetera::home_dir().ok().as_deref())
    }

    fn is_trusted_with_home(&self, candidate: &Path, home: Option<&Path>) -> bool {
        let target = normalize_trust_path(candidate);
        let repository = repository_root(&target);
        let covers = |root: &Path| {
            repository.is_some()
                && target.starts_with(root)
                && repository_root(root) == repository
                && !home.is_some_and(|home| holds_home(root, home))
        };
        self.roots
            .iter()
            .any(|root| target == *root || covers(root))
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

mod git_signs;
pub mod history;
pub mod report;
pub mod shipped;
pub use self::git_signs::GitSignsConfig;
mod tab_close;
pub use self::tab_close::TabCloseButtonName;
#[cfg(test)]
mod tests;
pub mod version;
