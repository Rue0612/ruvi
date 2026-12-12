//! Editor state management, window options, clipboard abstraction, and immutable render snapshots.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use compact_str::CompactString;
use thiserror::Error;

use crate::buffer::{Buffer, UndoOutcome};
use crate::coords::{BufferPoint, BufferRow, CharIdx, DisplayCol, VisualPoint, VisualRow};
use crate::diff::{
    AlignedDiffRow, DiffHunk, DiffRowKind, align_diff_rows, compute_hunks, diff_inline_bytes,
    diff_line_count, next_hunk_for_side, prev_hunk_for_side,
};
use crate::display_map::DisplayMap;
use crate::io::{self, IoError};
use crate::layout::{
    Divider, JumpEntry, JumpList, LayoutError, NavDirection, Rect, SplitAxis, TabPage, WindowRect,
};
use crate::placement::{WindowKind, WindowOpen, WindowPlacement};
use crate::quickfix::{QuickfixEntry, QuickfixList};
use crate::registers::{RegisterEntry, RegisterName, RegisterReadContext, RegisterStore};
use crate::tx::{BufferVersion, InputEdit, Transaction, TxError};
use crate::window_mru::WindowMru;

/// Unique identifier for an open [`Buffer`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BufferId(pub u64);

/// Unique identifier for an editor window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WindowId(pub u64);

/// Unique identifier for an editor tabpage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TabId(pub u64);

/// Unique identifier for a floating window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FloatId(pub u64);

/// Errors returned by [`Clipboard`] implementations.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ClipboardError {
    /// Clipboard backend is unavailable in the current environment.
    #[error("clipboard unavailable: {0}")]
    Unavailable(String),
    /// Reading or writing clipboard contents failed.
    #[error("clipboard operation failed: {0}")]
    Failed(String),
}

/// Pure clipboard interface decoupled from OS windowing crates (implemented by `arboard` in `ruvi`).
pub trait Clipboard: Send + Sync {
    /// Retrieves plain UTF-8 text from the clipboard.
    fn get_text(&mut self) -> Result<String, ClipboardError>;
    /// Writes plain UTF-8 text to the clipboard.
    fn set_text(&mut self, text: &str) -> Result<(), ClipboardError>;
}

/// Deterministic in-memory [`Clipboard`] implementation for headless tests.
#[derive(Clone, Debug, Default)]
pub struct MemoryClipboard {
    text: String,
}

impl MemoryClipboard {
    /// Creates an empty [`MemoryClipboard`].
    #[must_use]
    pub const fn new() -> Self {
        Self {
            text: String::new(),
        }
    }
}

impl Clipboard for MemoryClipboard {
    fn get_text(&mut self) -> Result<String, ClipboardError> {
        Ok(self.text.clone())
    }

    fn set_text(&mut self, text: &str) -> Result<(), ClipboardError> {
        self.text.clear();
        self.text.push_str(text);
        Ok(())
    }
}

/// Invisible-whitespace glyphs rendered when `list = true`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListChars {
    /// Representation of a horizontal tab (`\t`), defaulting to `"» "`.
    pub tab: CompactString,
    /// Representation of trailing spaces, defaulting to `'·'`.
    pub trail: char,
    /// Representation of non-breaking spaces (`U+00A0`), defaulting to `'␣'`.
    pub nbsp: char,
}

impl Default for ListChars {
    fn default() -> Self {
        Self {
            tab: CompactString::const_new("» "),
            trail: '·',
            nbsp: '␣',
        }
    }
}

/// Per-window display and scroll options (defaulting to Rue's Neovim config).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowOptions {
    /// Show absolute line numbers (`true`).
    pub number: bool,
    /// Show relative line numbers (`false`).
    pub relativenumber: bool,
    /// Soft-wrap long lines at the viewport boundary (`true`).
    pub wrap: bool,
    /// Preserve leading indentation on soft-wrapped continuation lines (`true`).
    pub breakindent: bool,
    /// Tabstop column width (`8`).
    pub tabstop: u8,
    /// Render invisible whitespace characters using [`ListChars`] (`true`).
    pub list: bool,
    /// Characters used when `list` is enabled.
    pub listchars: ListChars,
    /// Highlight the screen line containing the cursor (`true`).
    pub cursorline: bool,
    /// Always reserve the sign column (`true`, matching `signcolumn = "yes"`).
    pub signcolumn: bool,
    /// Show fold markers in the gutter after the line numbers (`▾` open /
    /// `▸` closed on lines where a fold starts, like snacks.nvim's
    /// statuscolumn), clickable to toggle the fold.
    pub foldcolumn: bool,
    /// With `foldcolumn`, also mark open folds (`▾`), not only closed ones (`true`).
    pub fold_open_markers: bool,
    /// Show marks (`a`-`z`, `A`-`Z`) in the sign column on their lines (`false`).
    pub mark_signs: bool,
    /// Draw indent guides like indent-blankline.nvim (`false`).
    pub indent_guides: bool,
    /// With `indent_guides`, highlight the tree-sitter scope around the cursor (`false`).
    pub indent_scope: bool,
    /// Highlight `TODO:`, `FIXME:`, ... in comments like todo-comments.nvim (`false`).
    pub todo_comments: bool,
    /// Minimum visual rows kept above/below the cursor when scrolling (`10`).
    pub scrolloff: u16,
}

impl Default for WindowOptions {
    fn default() -> Self {
        Self {
            number: true,
            relativenumber: false,
            wrap: true,
            breakindent: true,
            tabstop: 8,
            list: true,
            listchars: ListChars::default(),
            cursorline: true,
            signcolumn: true,
            foldcolumn: false,
            fold_open_markers: true,
            mark_signs: false,
            indent_guides: false,
            indent_scope: false,
            todo_comments: false,
            scrolloff: 10,
        }
    }
}

/// Snapshot of an active Ex/search command line for rendering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CmdlineSnapshot {
    /// Leading prompt character (`':'`, `'/'`, `'?'`).
    pub prompt: char,
    /// Current command-line input text.
    pub text: String,
    /// Byte offset of the cursor within `text`.
    pub cursor_byte: usize,
    /// Completion popup for an Ex line, when one is open.
    pub completion: Option<CmdlineCompletionSnapshot>,
}

/// The visible slice of the Ex command-line completion popup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CmdlineCompletionSnapshot {
    /// Byte offset in the line where the completed word starts.
    pub start_byte: usize,
    /// Visible rows as `(label, detail)`.
    pub items: Vec<(String, String)>,
    /// Selected row among [`Self::items`], if any.
    pub selected: Option<usize>,
    /// Candidates in all, including those scrolled out of view.
    pub total: usize,
}

/// Snapshot of a floating window overlay for rendering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FloatSnapshot {
    /// Floating window identifier.
    pub id: FloatId,
    /// Optional border title.
    pub title: Option<String>,
    /// Text lines inside the float.
    pub lines: Vec<String>,
    /// Top-left terminal row.
    pub row: u16,
    /// Top-left terminal column.
    pub col: u16,
    /// Outer width in terminal cells.
    pub width: u16,
    /// Outer height in terminal cells.
    pub height: u16,
}

/// A float anchored below (or above) the cursor, such as the diagnostics
/// float that `]d` opens. The renderer places it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CursorFloatSnapshot {
    /// Border title.
    pub title: String,
    /// Lines, each with the severity that colors it.
    pub lines: Vec<(crate::diagnostics::DiagnosticSeverity, String)>,
    /// Plain text (hover): drawn in the theme's float color, not by severity.
    pub plain: bool,
}

/// The cursor float and what it was opened for; it closes when any of that changes.
#[derive(Clone, Debug)]
struct CursorFloatState {
    buffer: BufferId,
    cursor: CharIdx,
    version: BufferVersion,
    float: CursorFloatSnapshot,
}

/// Visual selection shape rendered for the active window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VisualSelectionKind {
    /// Character-wise visual selection (`v`).
    Char,
    /// Line-wise visual selection (`V`).
    Line,
    /// Rectangular block-wise visual selection (`<C-v>`).
    Block,
}

/// Active visual selection state projected into [`RenderSnapshot`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisualSelectionSnapshot {
    /// Visual mode kind (`Char`, `Line`, or `Block`).
    pub kind: VisualSelectionKind,
    /// Visual anchor position in buffer character coordinates.
    pub anchor: CharIdx,
    /// Visual cursor position in buffer character coordinates.
    pub cursor: CharIdx,
    /// Whether `$` was pressed in Block mode to extend to end-of-line per row.
    pub block_want_eol: bool,
}

/// Summary of an open tabpage for tabline rendering and hit-testing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabSnapshot {
    /// Tabpage identifier.
    pub id: TabId,
    /// Display label for the tab.
    pub label: String,
    /// `true` if this is the active tabpage.
    pub active: bool,
    /// `true` if any window in this tabpage displays a modified buffer.
    pub dirty: bool,
    /// Number of windows in this tabpage (shown before the label when above 1).
    pub window_count: usize,
}

/// Whether the tabline row is shown, like Vim's `showtabline`: `0` never,
/// `1` only with two or more tabpages, `2` always. Needs at least 3 rows.
#[must_use]
pub const fn tabline_visible(showtabline: u8, tab_count: usize, term_rows: u16) -> bool {
    term_rows >= 3
        && match showtabline {
            0 => false,
            1 => tab_count >= 2,
            _ => true,
        }
}

/// Shortens every directory of `path` to its first character, like Vim's
/// tabline labels: `crates/ruvi/src/main.rs` becomes `c/r/s/main.rs`.
#[must_use]
pub fn shorten_dirs(path: &str) -> String {
    let parts: Vec<&str> = path.split('/').collect();
    let last = parts.len().saturating_sub(1);
    parts
        .iter()
        .enumerate()
        .map(|(i, part)| {
            if i == last || part.is_empty() {
                (*part).to_owned()
            } else {
                let mut chars = part.chars();
                let first = chars.next().unwrap_or_default();
                if first == '.' {
                    chars
                        .next()
                        .map_or_else(|| ".".to_owned(), |c| format!(".{c}"))
                } else if first == '~' {
                    "~".to_owned()
                } else {
                    first.to_string()
                }
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Distinguishes global quickfix windows from per-window location list windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum QfWindowKind {
    /// Global quickfix list (`:copen`).
    Quickfix,
    /// Location list belonging to a specific origin [`WindowId`] (`:lopen`).
    Location(WindowId),
}

/// Global mark (`'A'..='Z'` or `'0'..='9'`) storing buffer ID, optional path, and position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlobalMark {
    /// Target buffer ID if currently loaded.
    pub buffer_id: Option<BufferId>,
    /// File path for reopening closed buffers.
    pub path: Option<PathBuf>,
    /// 0-based buffer row.
    pub row: BufferRow,
    /// 0-based UTF-8 byte column within `row`.
    pub byte_col: usize,
}

/// Single line diff row for `inccommand=split` live `:substitute` preview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubstitutePreviewRow {
    /// 0-based buffer row index.
    pub row: BufferRow,
    /// Original line text.
    pub before: String,
    /// Proposed line text after substitution.
    pub after: String,
}

/// Live preview snapshot for `inccommand=split` (`:substitute`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubstitutePreviewSnapshot {
    /// Preview rows (capped for display).
    pub lines: Vec<SubstitutePreviewRow>,
    /// Total number of matches across the targeted range.
    pub total_matches: usize,
    /// Total number of lines modified by the substitution.
    pub affected_lines: usize,
}

/// The just-yanked text, highlighted until `until` (`vim.hl.on_yank()`).
#[derive(Clone, Debug)]
struct YankFlash {
    buffer_id: BufferId,
    rows: BTreeMap<BufferRow, Vec<(usize, usize)>>,
    until: std::time::Instant,
}

/// Immutable per-window snapshot inside [`RenderSnapshot`] for multi-pane rendering.
#[derive(Clone, Debug)]
pub struct WindowRenderSnapshot {
    /// Window identifier.
    pub window_id: WindowId,
    /// Displayed buffer identifier.
    pub buffer_id: BufferId,
    /// Outer terminal-cell rectangle allocated to this window (including statusline row).
    pub rect: Rect,
    /// `O(1)` shared snapshot of the buffer's [`ropey::Rope`].
    pub rope: ropey::Rope,
    /// Buffer version at snapshot time.
    pub version: BufferVersion,
    /// Soft-wrapped display map matching this window's viewport and options.
    pub display_map: Arc<DisplayMap>,
    /// Topmost visible visual row.
    pub top_visual_row: VisualRow,
    /// Leftmost visible display column.
    pub left_col: DisplayCol,
    /// Cursor position as `(buffer_row, buffer_char_idx, visual_point)`.
    pub cursor: (BufferRow, CharIdx, VisualPoint),
    /// Window-local display options.
    pub options: WindowOptions,
    /// Whether the displayed buffer has unsaved changes.
    pub dirty: bool,
    /// Whether the displayed buffer is read-only.
    pub readonly: bool,
    /// Display path/name of the buffer, if bound to a file.
    pub file_name: Option<String>,
    /// Whether this window is the currently focused window.
    pub active: bool,
    /// Per-row diff classification when paired in diff mode.
    pub diff_highlights: BTreeMap<BufferRow, DiffRowKind>,
    /// Per-row inline changed byte ranges `(start, end)` when paired in diff mode.
    pub diff_inline: BTreeMap<BufferRow, Vec<(usize, usize)>>,
    /// Number of virtual filler rows inserted immediately before each buffer row.
    pub diff_filler_before: BTreeMap<BufferRow, u16>,
    /// Number of virtual filler rows appended after the last buffer row.
    pub diff_filler_eof: u16,
    /// Search match byte ranges `(start, end)` per buffer row.
    pub search_highlights: BTreeMap<BufferRow, Vec<(usize, usize)>>,
    /// Just-yanked text byte ranges `(start, end)` per buffer row (flash).
    pub yank_highlights: BTreeMap<BufferRow, Vec<(usize, usize)>>,
    /// Focused search match `(row, start_byte, end_byte)` for `CurSearch` highlight.
    pub current_search_match: Option<(BufferRow, usize, usize)>,
    /// Tree-sitter highlight spans for the visible rows.
    pub syntax_highlights: BTreeMap<BufferRow, crate::highlight::RowHighlights>,
    /// Visible rows where a fold starts: `true` when that fold is closed.
    pub fold_markers: BTreeMap<BufferRow, bool>,
    /// Visible rows holding a mark (`a`-`z`, `A`-`Z`) when `mark_signs` is on.
    pub mark_signs: BTreeMap<BufferRow, char>,
    /// Indent guide cells per visible row (`indent_guides`), drawn over the
    /// line from display column 0.
    pub indent_guides: BTreeMap<BufferRow, crate::indent_guides::GuideRow>,
    /// Todo comment highlights per visible row (`todo_comments`).
    pub todo_comments: BTreeMap<BufferRow, crate::todo_comments::TodoRow>,
    /// Language server diagnostics per visible row (signs, undercurls, virtual text).
    pub diagnostics: BTreeMap<BufferRow, crate::diagnostics::DiagnosticRow>,
    /// Diagnostics of the whole buffer by severity (`Error`, `Warn`, `Info`, `Hint`).
    pub diagnostic_counts: [usize; 4],
    /// File type of the displayed buffer (`rust`, `markdown`, ...), if known.
    pub filetype: Option<String>,
    /// Line ending the displayed buffer is saved with.
    pub line_ending: crate::buffer::LineEnding,
}

/// Immutable per-frame view of editor state consumed by `ruvi-tui`.
#[derive(Clone, Debug)]
pub struct RenderSnapshot {
    /// `O(1)` shared snapshot of the active buffer's [`ropey::Rope`].
    pub rope: ropey::Rope,
    /// Active buffer ID.
    pub buffer_id: BufferId,
    /// Active window ID.
    pub window_id: WindowId,
    /// Active buffer version at the time of snapshot.
    pub version: BufferVersion,
    /// Soft-wrapped display map matching the active window's viewport & options.
    pub display_map: Arc<DisplayMap>,
    /// Topmost visible visual row in the viewport.
    pub top_visual_row: VisualRow,
    /// Leftmost visible display column (when `wrap = false`).
    pub left_col: DisplayCol,
    /// Cursor position as `(buffer_row, buffer_char_idx, visual_point)`.
    pub cursor: (BufferRow, CharIdx, VisualPoint),
    /// Active window options.
    pub options: WindowOptions,
    /// Whether the active buffer has unsaved changes.
    pub dirty: bool,
    /// Whether the active buffer is marked read-only.
    pub readonly: bool,
    /// Display path/name of the active buffer, if bound to a file.
    pub file_name: Option<String>,
    /// Active command line overlay, if in Command mode.
    pub cmdline: Option<CmdlineSnapshot>,
    /// Optional status/error message.
    pub status_msg: Option<String>,
    /// Floating window overlays.
    pub floats: Vec<FloatSnapshot>,
    /// Float anchored at the cursor of the active window, if any.
    pub cursor_float: Option<CursorFloatSnapshot>,
    /// Current modal mode label (e.g., `"NORMAL"`, `"INSERT"`, `"COMMAND"`).
    pub mode: String,
    /// Open tabpages in display order.
    pub tabs: Vec<TabSnapshot>,
    /// Visible windows in the active tabpage.
    pub windows: Vec<WindowRenderSnapshot>,
    /// Split dividers in the active tabpage.
    pub dividers: Vec<Divider>,
    /// Active visual selection in the focused window, if any.
    pub visual_selection: Option<VisualSelectionSnapshot>,
    /// Live `:substitute` preview (`inccommand=split`), if active.
    pub substitute_preview: Option<SubstitutePreviewSnapshot>,
    /// Active `:confirm` prompt text displayed on the command-line row, if any.
    pub confirm_prompt: Option<String>,
    /// Statusline style and data set by the host.
    pub statusline: crate::statusline::StatuslineSettings,
    /// Tabline policy (`showtabline`: `0` never, `1` with 2+ tabs, `2` always).
    pub showtabline: u8,
}

/// Per-window state including cursor, scroll offset, options, and cached [`DisplayMap`].
#[derive(Clone, Debug)]
pub struct WindowState {
    /// Window identifier.
    pub id: WindowId,
    /// Currently displayed buffer ID.
    pub buffer_id: BufferId,
    /// Previously displayed buffer ID in this window (`"#`).
    pub alternate_buffer: Option<BufferId>,
    /// Cursor offset in characters within the buffer.
    pub cursor: CharIdx,
    /// Topmost visible visual row.
    pub top_visual_row: VisualRow,
    /// Leftmost visible display column.
    pub left_col: DisplayCol,
    /// Window-local display options.
    pub options: WindowOptions,
    /// Per-window jump history (`<C-o>` / `<C-i>`).
    pub jumplist: JumpList,
    /// Per-window location list (`:lopen` / `:lnext`).
    pub loclist: QuickfixList,
    /// Synchronize vertical scrolling with sibling `scrollbind` windows.
    pub scrollbind: bool,
    /// Enable side-by-side structural diff highlights in this window.
    pub diff_mode: bool,
    /// Quickfix or location-list window classification, if this is a `"qf"` window.
    pub qf_kind: Option<QfWindowKind>,
    /// Origin window ID to jump back into from a `"qf"` window.
    pub qf_origin_window: Option<WindowId>,
    /// Text viewport dimensions `(cols, rows)`.
    viewport: (u16, u16),
    display_map: Arc<DisplayMap>,
    /// Closed folds in this window as `(start_row, end_row)`, possibly nested.
    closed_folds: Vec<(usize, usize)>,
    /// Bumped whenever `closed_folds` changes, to invalidate the display map.
    fold_version: u64,
    /// Buffer version `closed_folds` match. After an edit they are ignored
    /// until [`EditorState::sync_syntax`] moves them to follow it.
    folds_buffer_version: BufferVersion,
    cached_buffer_id: BufferId,
    cached_version: BufferVersion,
    cached_params: (u16, bool, bool, u8, u64),
}

impl WindowState {
    fn new(
        id: WindowId,
        buffer_id: BufferId,
        options: WindowOptions,
        viewport: (u16, u16),
    ) -> Self {
        Self {
            id,
            buffer_id,
            alternate_buffer: None,
            cursor: CharIdx(0),
            top_visual_row: VisualRow(0),
            left_col: DisplayCol(0),
            options,
            jumplist: JumpList::new(),
            loclist: QuickfixList::new(),
            scrollbind: false,
            diff_mode: false,
            qf_kind: None,
            qf_origin_window: None,
            viewport,
            display_map: Arc::new(DisplayMap::new()),
            closed_folds: Vec::new(),
            fold_version: 0,
            folds_buffer_version: BufferVersion(0),
            cached_buffer_id: BufferId(0),
            cached_version: BufferVersion(u64::MAX),
            cached_params: (0, false, false, 0, 0),
        }
    }

    /// Returns the window's text viewport `(cols, rows)`.
    #[must_use]
    pub const fn viewport(&self) -> (u16, u16) {
        self.viewport
    }

    /// Returns the window's current [`DisplayMap`].
    #[must_use]
    pub fn display_map(&self) -> &Arc<DisplayMap> {
        &self.display_map
    }
}

#[derive(Clone, Debug)]
struct DiffPairCache {
    left_win: WindowId,
    left_buf: BufferId,
    left_ver: BufferVersion,
    right_win: WindowId,
    right_buf: BufferId,
    right_ver: BufferVersion,
    hunks: Vec<DiffHunk>,
    aligned_rows: Vec<AlignedDiffRow>,
    left_highlights: BTreeMap<BufferRow, DiffRowKind>,
    right_highlights: BTreeMap<BufferRow, DiffRowKind>,
    left_inline: BTreeMap<BufferRow, Vec<(usize, usize)>>,
    right_inline: BTreeMap<BufferRow, Vec<(usize, usize)>>,
    left_filler_before: BTreeMap<BufferRow, u16>,
    right_filler_before: BTreeMap<BufferRow, u16>,
    left_filler_eof: u16,
    right_filler_eof: u16,
}

/// Central headless editor state owning buffers, windows, tabs, registers, and clipboard.
pub struct EditorState {
    buffers: BTreeMap<BufferId, Buffer>,
    windows: BTreeMap<WindowId, WindowState>,
    tabs: BTreeMap<TabId, Vec<WindowId>>,
    tab_pages: BTreeMap<TabId, TabPage>,
    tab_order: Vec<TabId>,
    active_window: WindowId,
    active_tab: TabId,
    next_buffer_id: u64,
    next_window_id: u64,
    next_tab_id: u64,
    next_float_id: u64,
    splitright: bool,
    splitbelow: bool,
    clipboard: Box<dyn Clipboard>,
    registers: RegisterStore,
    /// Last yank or delete into a register, until [`EditorState::take_yank_event`].
    last_yank: Option<YankEvent>,
    global_marks: BTreeMap<char, GlobalMark>,
    quickfix: QuickfixList,
    diagnostics: crate::diagnostics::DiagnosticStore,
    cursor_float: Option<CursorFloatState>,
    floats: Vec<FloatSnapshot>,
    visual_selection: Option<VisualSelectionSnapshot>,
    search_highlights: BTreeMap<BufferRow, Vec<(usize, usize)>>,
    current_search_match: Option<(BufferRow, usize, usize)>,
    yank_flash: Option<YankFlash>,
    yank_flash_duration: Option<std::time::Duration>,
    substitute_preview: Option<SubstitutePreviewSnapshot>,
    confirm_prompt: Option<String>,
    last_layout_area: Rect,
    diff_cache: Option<Arc<DiffPairCache>>,
    default_options: WindowOptions,
    #[cfg(feature = "treesitter")]
    syntax_map: crate::syntax_map::SyntaxMap,
    syntax_pending: bool,
    statusline: crate::statusline::StatuslineSettings,
    showtabline: u8,
    /// Where new windows open (`[windows]`); Vim's splits until configured.
    window_placement: WindowPlacement,
    /// Focus history across all tabpages, for [`EditorState::switch_recent_window`].
    window_mru: WindowMru,
    /// Cursor before the user command that is in progress, used as the undo
    /// cursor of its changes. See [`EditorState::set_undo_origin`].
    undo_origin: Option<(BufferId, CharIdx)>,
}

impl Default for EditorState {
    fn default() -> Self {
        Self::new()
    }
}

impl EditorState {
    /// Creates an [`EditorState`] with an initial empty scratch buffer, window, tab,
    /// and [`MemoryClipboard`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_options(WindowOptions::default(), Box::new(MemoryClipboard::new()))
    }

    /// Creates an [`EditorState`] using custom default [`WindowOptions`] and [`Clipboard`].
    #[must_use]
    pub fn with_options(options: WindowOptions, clipboard: Box<dyn Clipboard>) -> Self {
        let mut buffers = BTreeMap::new();
        let buf_id = BufferId(1);
        buffers.insert(buf_id, Buffer::new());

        let win_id = WindowId(1);
        let mut win = WindowState::new(win_id, buf_id, options.clone(), (80, 24));
        if let Some(buf) = buffers.get(&buf_id) {
            rebuild_window_display_map(&mut win, buf);
        }

        let mut windows = BTreeMap::new();
        windows.insert(win_id, win);

        let tab_id = TabId(1);
        let mut tabs = BTreeMap::new();
        tabs.insert(tab_id, vec![win_id]);
        let mut tab_pages = BTreeMap::new();
        tab_pages.insert(tab_id, TabPage::new(tab_id, win_id));

        Self {
            buffers,
            windows,
            tabs,
            tab_pages,
            tab_order: vec![tab_id],
            active_window: win_id,
            active_tab: tab_id,
            next_buffer_id: 2,
            next_window_id: 2,
            next_tab_id: 2,
            next_float_id: 1,
            splitright: true,
            splitbelow: true,
            clipboard,
            registers: RegisterStore::new(),
            last_yank: None,
            global_marks: BTreeMap::new(),
            quickfix: QuickfixList::new(),
            diagnostics: crate::diagnostics::DiagnosticStore::default(),
            cursor_float: None,
            floats: Vec::new(),
            visual_selection: None,
            search_highlights: BTreeMap::new(),
            current_search_match: None,
            yank_flash: None,
            yank_flash_duration: None,
            substitute_preview: None,
            confirm_prompt: None,
            last_layout_area: Rect {
                row: 0,
                col: 0,
                width: 80,
                height: 24,
            },
            diff_cache: None,
            default_options: options,
            #[cfg(feature = "treesitter")]
            syntax_map: crate::syntax_map::SyntaxMap::default(),
            syntax_pending: false,
            statusline: crate::statusline::StatuslineSettings::default(),
            showtabline: 1,
            window_placement: WindowPlacement::uniform(WindowOpen::Split),
            window_mru: WindowMru::new(win_id),
            undo_origin: None,
        }
    }

    /// Uses `registry` to attach Tree-sitter grammars to buffers by file type.
    #[cfg(feature = "treesitter")]
    pub fn set_grammar_registry(&mut self, registry: Arc<crate::treesitter::GrammarRegistry>) {
        self.syntax_map.set_registry(registry);
    }

    /// Tree-sitter fold ranges for buffer `id` (as of the last [`EditorState::sync_syntax`]).
    #[cfg(feature = "treesitter")]
    #[must_use]
    pub fn fold_ranges(&self, id: BufferId) -> Vec<crate::treesitter::FoldRange> {
        self.buffers.get(&id).map_or_else(Vec::new, |b| {
            self.syntax_map.fold_ranges(id, b.rope()).to_vec()
        })
    }

    /// Grammar name highlighting buffer `id`, if any.
    #[cfg(feature = "treesitter")]
    #[must_use]
    pub fn buffer_language(&self, id: BufferId) -> Option<&str> {
        self.syntax_map.language(id)
    }

    /// Brings the syntax trees of visible buffers up to date, parsing for at
    /// most `budget`. Call once before [`EditorState::render_snapshot`].
    ///
    /// Returns `true` when a parse is still unfinished and another frame
    /// should be rendered soon. Always `false` without the `treesitter` feature.
    #[allow(clippy::missing_const_for_fn, unused_variables)]
    pub fn sync_syntax(&mut self, budget: std::time::Duration) -> bool {
        #[cfg(feature = "treesitter")]
        {
            let visible: Vec<BufferId> = self
                .tabs
                .get(&self.active_tab)
                .into_iter()
                .flatten()
                .filter_map(|w| self.windows.get(w).map(|w| w.buffer_id))
                .collect();
            self.syntax_pending = self.syntax_map.sync(&mut self.buffers, &visible, budget);
            for (id, edits) in self.syntax_map.take_drained_edits() {
                let Some(buf) = self.buffers.get(&id) else {
                    continue;
                };
                for win in self.windows.values_mut() {
                    if win.buffer_id == id && !win.closed_folds.is_empty() {
                        shift_closed_folds(&mut win.closed_folds, &edits, buf.len_lines());
                        win.fold_version += 1;
                        win.folds_buffer_version = buf.version();
                        rebuild_window_display_map(win, buf);
                    }
                }
            }
        }
        self.syntax_pending
    }

    /// Fold ranges of the active buffer as `(start_row, end_row)`.
    fn active_fold_ranges(&self) -> Vec<(usize, usize)> {
        #[cfg(feature = "treesitter")]
        {
            self.fold_ranges(self.active_buffer_id())
                .into_iter()
                .map(|f| (f.start_row, f.end_row))
                .collect()
        }
        #[cfg(not(feature = "treesitter"))]
        {
            Vec::new()
        }
    }

    /// The outermost closed fold of the active window containing buffer
    /// `row`, as `(start_row, end_row)`. The whole range shows as one line.
    #[must_use]
    pub fn closed_fold_at(&self, row: usize) -> Option<(usize, usize)> {
        outermost_closed_fold(self.closed_folds(), row)
    }

    /// Closed folds of the active window, as `(start_row, end_row)`.
    #[must_use]
    pub fn closed_folds(&self) -> &[(usize, usize)] {
        let win = &self.windows[&self.active_window];
        live_closed_folds(win, &self.buffers[&win.buffer_id])
    }

    /// `zc`: closes `count` levels of folds around the cursor line, innermost
    /// first. Returns `false` when there is no fold to close (`E490`).
    pub fn fold_close(&mut self, count: usize) -> bool {
        let row = self.cursor_row_byte_col().0.0;
        let ranges = self.active_fold_ranges();
        self.edit_closed_folds(|closed| {
            let mut changed = false;
            for _ in 0..count.max(1) {
                let next = ranges
                    .iter()
                    .filter(|&&(s, e)| s <= row && row <= e && !closed.contains(&(s, e)))
                    .min_by_key(|&&(s, e)| e - s)
                    .copied();
                let Some(fold) = next else { break };
                closed.push(fold);
                changed = true;
            }
            changed
        })
    }

    /// `zo`: opens `count` levels of closed folds around the cursor line,
    /// outermost first. Returns `false` when no fold was found (`E490`).
    pub fn fold_open(&mut self, count: usize) -> bool {
        let row = self.cursor_row_byte_col().0.0;
        let any_fold = self
            .active_fold_ranges()
            .iter()
            .any(|&(s, e)| s <= row && row <= e);
        let opened = self.edit_closed_folds(|closed| {
            let mut changed = false;
            for _ in 0..count.max(1) {
                let Some(fold) = outermost_closed_fold(closed, row) else {
                    break;
                };
                closed.retain(|&f| f != fold);
                changed = true;
            }
            changed
        });
        opened || any_fold
    }

    /// `za`: opens the closed fold under the cursor, or closes the innermost
    /// open one. Returns `false` when there is no fold (`E490`).
    pub fn fold_toggle(&mut self, count: usize) -> bool {
        let row = self.cursor_row_byte_col().0.0;
        if self.closed_fold_at(row).is_some() {
            self.fold_open(count)
        } else {
            self.fold_close(count)
        }
    }

    /// Closes rows `start..=end` as one fold in the active window, whether
    /// or not the syntax tree has such a fold (like Vim's `:{range}fold`, but
    /// forgotten once opened). Ranges of fewer than two rows are ignored.
    pub fn close_fold_range(&mut self, start: usize, end: usize) {
        let last = self.active_buffer().len_lines().saturating_sub(1);
        let end = end.min(last);
        if start >= end {
            return;
        }
        self.edit_closed_folds(|closed| {
            if closed.contains(&(start, end)) {
                return false;
            }
            closed.push((start, end));
            closed.sort_unstable();
            true
        });
    }

    /// `zR`: opens every fold in the active window.
    pub fn fold_open_all(&mut self) {
        self.edit_closed_folds(|closed| {
            let changed = !closed.is_empty();
            closed.clear();
            changed
        });
    }

    /// `zM`: closes every fold in the active window.
    pub fn fold_close_all(&mut self) {
        let ranges = self.active_fold_ranges();
        self.edit_closed_folds(|closed| {
            let missing: Vec<_> = ranges
                .iter()
                .filter(|f| !closed.contains(f))
                .copied()
                .collect();
            closed.extend_from_slice(&missing);
            closed.sort_unstable();
            !missing.is_empty()
        });
    }

    /// Applies `f` to the active window's closed folds and refreshes the view
    /// when it reports a change. Returns what `f` returned.
    fn edit_closed_folds(&mut self, f: impl FnOnce(&mut Vec<(usize, usize)>) -> bool) -> bool {
        let bid = self.active_buffer_id();
        let win = self.windows.get_mut(&self.active_window).unwrap();
        if win.folds_buffer_version != self.buffers[&bid].version() {
            // Folds not yet moved to follow an edit can't be trusted.
            win.closed_folds.clear();
        }
        if !f(&mut win.closed_folds) {
            return false;
        }
        let old_top = win.top_visual_row;
        win.fold_version += 1;
        let buf = &self.buffers[&bid];
        win.folds_buffer_version = buf.version();
        rebuild_window_display_map(win, buf);
        ensure_cursor_visible_in_window(win, buf);
        self.sync_scrollbind_from_active(old_top);
        true
    }

    /// `true` when the last [`EditorState::sync_syntax`] left a parse unfinished.
    #[must_use]
    pub const fn syntax_pending(&self) -> bool {
        self.syntax_pending
    }

    /// Syntax highlights for the rows a window currently shows.
    #[allow(clippy::unused_self)]
    fn window_syntax_highlights(
        &self,
        win: &WindowState,
        buf: &Buffer,
        height: u16,
    ) -> BTreeMap<BufferRow, crate::highlight::RowHighlights> {
        #[cfg(feature = "treesitter")]
        {
            self.syntax_map.row_highlights(
                win.buffer_id,
                buf.rope(),
                visible_buffer_rows(win, height),
            )
        }
        #[cfg(not(feature = "treesitter"))]
        {
            let _ = (win, buf, height);
            BTreeMap::new()
        }
    }

    /// Fold markers for the rows a window shows: rows where a fold starts,
    /// `true` when that fold is closed. Empty unless `foldcolumn` is on.
    fn window_fold_markers(
        &self,
        win: &WindowState,
        buf: &Buffer,
        height: u16,
    ) -> BTreeMap<BufferRow, bool> {
        if !win.options.foldcolumn {
            return BTreeMap::new();
        }
        let rows = visible_buffer_rows(win, height);
        let closed = live_closed_folds(win, buf);
        let mut markers: BTreeMap<BufferRow, bool> = closed
            .iter()
            .filter(|(s, _)| rows.contains(s))
            .map(|&(s, _)| (BufferRow(s), true))
            .collect();
        #[cfg(feature = "treesitter")]
        for f in self
            .syntax_map
            .fold_ranges_starting_in(win.buffer_id, buf.rope(), rows.clone())
        {
            markers.entry(BufferRow(f.start_row)).or_insert(false);
        }
        // A closed fold hides the markers of the folds inside it.
        markers
            .retain(|row, _| outermost_closed_fold(closed, row.0).is_none_or(|(s, _)| s == row.0));
        if !win.options.fold_open_markers {
            markers.retain(|_, closed| *closed);
        }
        markers
    }

    /// Visible rows of `win` that hold a mark, for the sign column. Local marks
    /// (`a`-`z`) come first, then global marks (`A`-`Z`) of this buffer; the
    /// first name in that order wins a row.
    fn window_mark_signs(
        &self,
        win: &WindowState,
        buf: &Buffer,
        height: u16,
    ) -> BTreeMap<BufferRow, char> {
        let mut signs = BTreeMap::new();
        if !win.options.mark_signs || !win.options.signcolumn {
            return signs;
        }
        let rows = visible_buffer_rows(win, height);
        for (name, point) in buf.local_mark_points() {
            if rows.contains(&point.row.0) {
                signs.entry(point.row).or_insert(name);
            }
        }
        for (&name, mark) in &self.global_marks {
            if name.is_ascii_uppercase()
                && mark.buffer_id == Some(win.buffer_id)
                && rows.contains(&mark.row.0)
            {
                signs.entry(mark.row).or_insert(name);
            }
        }
        signs
    }

    /// Diagnostics for the rows `win` shows.
    fn window_diagnostics(
        &self,
        win: &WindowState,
        buf: &Buffer,
        height: u16,
    ) -> BTreeMap<BufferRow, crate::diagnostics::DiagnosticRow> {
        if self.diagnostics.is_empty() {
            return BTreeMap::new();
        }
        let all = self.diagnostics.for_buffer(win.buffer_id, buf);
        crate::diagnostics::rows(&all, buf, visible_buffer_rows(win, height))
            .into_iter()
            .map(|(row, d)| (BufferRow(row), d))
            .collect()
    }

    /// Records what `server` published for `id`; `base` is the buffer version
    /// the ranges of `items` are valid for (see [`crate::diagnostics`]).
    /// Returns `false` when the buffer is gone or its history no longer
    /// reaches `base`.
    pub fn publish_diagnostics(
        &mut self,
        id: BufferId,
        server: &str,
        base: BufferVersion,
        items: Vec<crate::diagnostics::Diagnostic>,
    ) -> bool {
        let Some(buf) = self.buffers.get(&id) else {
            return false;
        };
        self.diagnostics.publish(id, server, base, items, buf)
    }

    /// Carries every stored diagnostic to its buffer's current version and
    /// forgets those of closed buffers. Cheap when nothing changed.
    pub fn rebase_diagnostics(&mut self) {
        if self.diagnostics.is_empty() {
            return;
        }
        let alive: BTreeSet<BufferId> = self.buffers.keys().copied().collect();
        self.diagnostics.retain_buffers(&alive);
        for (id, buf) in &self.buffers {
            self.diagnostics.rebase_buffer(*id, buf);
        }
    }

    /// Forgets what `server` reported (it stopped).
    pub fn clear_server_diagnostics(&mut self, server: &str) {
        self.diagnostics.clear_server(server);
    }

    /// The active buffer's diagnostics at its current text.
    #[must_use]
    pub fn active_diagnostics(&self) -> Vec<crate::diagnostics::Diagnostic> {
        self.diagnostics
            .for_buffer(self.active_buffer_id(), self.active_buffer())
    }

    /// `]d` / `[d`: moves the cursor `count` diagnostics forward or back
    /// (wrapping) and returns the message to show, or `None` when the
    /// buffer has no diagnostics.
    pub fn jump_diagnostic(&mut self, forward: bool, count: usize) -> Option<String> {
        let all = self.active_diagnostics();
        let rope = self.active_buffer().rope();
        let cursor = rope.char_to_byte(self.cursor().0.min(rope.len_chars()));
        let target = crate::diagnostics::jump_target(&all, cursor, forward, count)?;
        let message = crate::diagnostics::jump_message(&all, target);
        let char_idx = CharIdx(rope.byte_to_char(target.range.start.min(rope.len_bytes())));
        self.set_cursor(char_idx);
        self.open_diagnostic_float(false);
        Some(message)
    }

    /// Opens the diagnostics float at the cursor, like `vim.diagnostic.open_float`:
    /// `line == false` shows what covers the cursor (after `]d`), `line == true`
    /// everything on the cursor's line (`<C-w>d`). Returns `false` when there is
    /// nothing to show. The float closes when the cursor or the text changes.
    pub fn open_diagnostic_float(&mut self, line: bool) -> bool {
        let all = self.active_diagnostics();
        let buf = self.active_buffer();
        let cursor = buf
            .rope()
            .char_to_byte(self.cursor().0.min(buf.rope().len_chars()));
        let shown = crate::diagnostics::at_cursor(&all, buf, cursor, line);
        if shown.is_empty() {
            self.cursor_float = None;
            return false;
        }
        self.cursor_float = Some(CursorFloatState {
            buffer: self.active_buffer_id(),
            cursor: self.cursor(),
            version: buf.version(),
            float: CursorFloatSnapshot {
                title: "Diagnostics".to_owned(),
                lines: crate::diagnostics::float_lines(&shown),
                plain: false,
            },
        });
        true
    }

    /// Opens a plain text float at the cursor (the LSP hover on `K`). It
    /// closes when the cursor or the text changes, like the diagnostics float.
    pub fn open_text_float(&mut self, title: &str, lines: Vec<String>) {
        let buf = self.active_buffer();
        self.cursor_float = Some(CursorFloatState {
            buffer: self.active_buffer_id(),
            cursor: self.cursor(),
            version: buf.version(),
            float: CursorFloatSnapshot {
                title: title.to_owned(),
                lines: lines
                    .into_iter()
                    .map(|l| (crate::diagnostics::DiagnosticSeverity::Info, l))
                    .collect(),
                plain: true,
            },
        });
    }

    /// Closes the cursor float when the cursor, buffer or text moved since it
    /// opened, or when `keep` is `false` (the mode left Normal).
    pub fn prune_cursor_float(&mut self, keep: bool) {
        let stale = match &self.cursor_float {
            None => return,
            Some(f) => {
                !keep
                    || f.buffer != self.active_buffer_id()
                    || f.cursor != self.cursor()
                    || f.version != self.active_buffer().version()
            }
        };
        if stale {
            self.cursor_float = None;
        }
    }

    /// `<leader>q`: fills the active window's location list with the buffer's
    /// diagnostics (`vim.diagnostic.setloclist`) and opens it. Returns the
    /// number of entries.
    pub fn diagnostics_to_loclist(&mut self) -> usize {
        use crate::diagnostics::DiagnosticSeverity as Sev;
        use crate::quickfix::DiagSeverity;
        let all = self.active_diagnostics();
        let buf = self.active_buffer();
        let rope = buf.rope();
        let path = buf.path().cloned().unwrap_or_default();
        let buffer_id = self.active_buffer_id();
        let entries: Vec<QuickfixEntry> = all
            .iter()
            .map(|d| {
                let start = d.range.start.min(rope.len_bytes());
                let row = rope.byte_to_line(start);
                QuickfixEntry {
                    path: path.clone(),
                    buffer_id: Some(buffer_id),
                    row: BufferRow(row),
                    col: start - rope.line_to_byte(row),
                    text: d.message.lines().next().unwrap_or("").trim().to_owned(),
                    severity: match d.severity {
                        Sev::Error => DiagSeverity::Error,
                        Sev::Warn => DiagSeverity::Warning,
                        Sev::Info => DiagSeverity::Info,
                        Sev::Hint => DiagSeverity::Hint,
                    },
                }
            })
            .collect();
        let count = entries.len();
        let list = self.active_loclist_mut();
        list.set_entries(entries);
        list.set_title(Some("Diagnostics".to_owned()));
        self.open_quickfix_window(QfWindowKind::Location(self.active_window));
        count
    }

    /// Indent guides for the rows `win` shows, computed like
    /// indent-blankline.nvim: from 30 lines above the view to 30 below.
    fn window_indent_guides(
        &self,
        win: &WindowState,
        buf: &Buffer,
        height: u16,
    ) -> BTreeMap<BufferRow, crate::indent_guides::GuideRow> {
        use crate::indent_guides::{GuideChars, IndentOptions, Scope, compute};
        const MARGIN: usize = 30;
        const EXCLUDED_FILETYPES: &[&str] = &[
            "lspinfo",
            "packer",
            "checkhealth",
            "help",
            "man",
            "gitcommit",
            "TelescopePrompt",
            "TelescopeResults",
            "",
        ];
        let mut guides = BTreeMap::new();
        if !win.options.indent_guides {
            return guides;
        }
        let filetype = self.buffer_filetype(win.buffer_id, buf).unwrap_or_default();
        if EXCLUDED_FILETYPES.contains(&filetype.as_str()) {
            return guides;
        }
        let rope = buf.rope();
        let line_count = rope.len_lines();
        let rows = visible_buffer_rows(win, height);
        let last_visible = rows.end.saturating_sub(2).min(line_count.saturating_sub(1));
        let start = rows.start.saturating_sub(MARGIN);
        let end = (last_visible + 1 + MARGIN).min(line_count);
        if start >= end {
            return guides;
        }
        let texts: Vec<String> = (start..end).map(|r| line_text(rope, r)).collect();
        let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
        let opts = IndentOptions {
            shiftwidth: usize::from(buf.options().shiftwidth),
            tabstop: usize::from(win.options.tabstop.max(1)),
            smart_indent_cap: true,
        };
        let list = win.options.list;
        let mut tab = win.options.listchars.tab.chars();
        let chars = GuideChars {
            indent: '\u{258e}',
            tab: list
                .then(|| {
                    let first = tab.next()?;
                    Some((first, tab.next().unwrap_or(' '), tab.next()))
                })
                .flatten(),
            trail: list.then_some(win.options.listchars.trail),
        };
        let scope = if win.options.indent_scope {
            self.indent_scope(win, buf)
                .map(|(start_row, end_row, end_col)| Scope {
                    start_row,
                    end_row,
                    end_col,
                    start_line: line_text(rope, start_row),
                    end_line: line_text(rope, end_row),
                })
        } else {
            None
        };
        for (i, drawn) in compute(&refs, start, opts, chars, scope.as_ref())
            .into_iter()
            .enumerate()
        {
            let row = start + i;
            if row < rows.start || row > last_visible {
                continue;
            }
            if !drawn.cells.is_empty() || !drawn.underlines.is_empty() {
                guides.insert(BufferRow(row), drawn);
            }
        }
        guides
    }

    /// Todo comment highlights for the rows `win` shows. Like
    /// todo-comments.nvim, keywords count only inside tree-sitter comments;
    /// scanning starts 10 rows above the view so multiline todos that begin
    /// above it still color their visible lines.
    #[cfg(feature = "treesitter")]
    fn window_todo_comments(
        &self,
        win: &WindowState,
        buf: &Buffer,
        height: u16,
        visible: &BTreeMap<BufferRow, crate::highlight::RowHighlights>,
    ) -> BTreeMap<BufferRow, crate::todo_comments::TodoRow> {
        use crate::highlight::{HighlightGroup, RowHighlights};
        const CONTEXT: usize = 10;
        let mut out = BTreeMap::new();
        if !win.options.todo_comments || self.syntax_map.language(win.buffer_id).is_none() {
            return out;
        }
        let rope = buf.rope();
        let rows = visible_buffer_rows(win, height);
        let end = rows.end.min(rope.len_lines());
        let start = rows.start.saturating_sub(CONTEXT);
        if start >= end {
            return out;
        }
        let above = self
            .syntax_map
            .row_highlights(win.buffer_id, rope, start..rows.start);
        let texts: Vec<String> = (start..end).map(|r| line_text(rope, r)).collect();
        let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
        let spans = |row: usize| -> Option<&RowHighlights> {
            let key = BufferRow(row);
            if row < rows.start {
                above.get(&key)
            } else {
                visible.get(&key)
            }
        };
        let todos = crate::todo_comments::compute(&refs, |i, col| {
            spans(start + i).is_some_and(|s| {
                s.iter()
                    .any(|&(a, b, g)| g == HighlightGroup::Comment && a <= col && col < b)
            })
        });
        for (i, todo) in todos.into_iter().enumerate() {
            if let Some(todo) = todo
                && start + i >= rows.start
            {
                out.insert(BufferRow(start + i), todo);
            }
        }
        out
    }

    #[cfg(not(feature = "treesitter"))]
    fn window_todo_comments(
        &self,
        win: &WindowState,
        buf: &Buffer,
        height: u16,
        visible: &BTreeMap<BufferRow, crate::highlight::RowHighlights>,
    ) -> BTreeMap<BufferRow, crate::todo_comments::TodoRow> {
        let _ = (win, buf, height, visible);
        BTreeMap::new()
    }

    /// The tree-sitter scope around `win`'s cursor (indent-blankline).
    #[cfg(feature = "treesitter")]
    fn indent_scope(&self, win: &WindowState, buf: &Buffer) -> Option<(usize, usize, usize)> {
        let (row, byte_col) = cursor_row_byte_col_for(win.cursor, buf);
        self.syntax_map.indent_scope(win.buffer_id, row.0, byte_col)
    }

    #[cfg(not(feature = "treesitter"))]
    #[allow(clippy::unused_self)]
    const fn indent_scope(
        &self,
        _win: &WindowState,
        _buf: &Buffer,
    ) -> Option<(usize, usize, usize)> {
        None
    }

    /// Clicking the fold marker on `row` of the active window: opens the
    /// closed fold starting there, or closes the fold starting there.
    /// Returns `false` when no fold starts on `row`.
    pub fn toggle_fold_starting_at(&mut self, row: usize) -> bool {
        if let Some(fold) = self.closed_fold_at(row).filter(|&(s, _)| s == row) {
            return self.edit_closed_folds(|closed| {
                closed.retain(|&f| f != fold);
                true
            });
        }
        let start_here = self
            .active_fold_ranges()
            .into_iter()
            .filter(|&(s, _)| s == row)
            .max_by_key(|&(s, e)| e - s);
        let Some(fold) = start_here else {
            return false;
        };
        self.edit_closed_folds(|closed| {
            closed.push(fold);
            closed.sort_unstable();
            true
        })
    }

    /// Returns the active [`WindowId`].
    #[must_use]
    pub const fn active_window_id(&self) -> WindowId {
        self.active_window
    }

    /// Returns the active [`TabId`].
    #[must_use]
    pub const fn active_tab_id(&self) -> TabId {
        self.active_tab
    }

    /// Returns the active [`BufferId`].
    #[must_use]
    pub fn active_buffer_id(&self) -> BufferId {
        self.windows[&self.active_window].buffer_id
    }

    /// Returns a shared reference to the active [`Buffer`].
    #[must_use]
    pub fn active_buffer(&self) -> &Buffer {
        let bid = self.active_buffer_id();
        &self.buffers[&bid]
    }

    /// Returns a shared reference to a [`Buffer`] by ID.
    #[must_use]
    pub fn buffer(&self, id: BufferId) -> Option<&Buffer> {
        self.buffers.get(&id)
    }

    /// Returns a mutable reference to a [`Buffer`] by ID.
    ///
    /// Note: prefer [`Self::commit_active`] / [`Self::commit_buffer`] when mutating text
    /// so the window [`DisplayMap`] and cursor stay synchronized.
    pub fn buffer_mut(&mut self, id: BufferId) -> Option<&mut Buffer> {
        self.buffers.get_mut(&id)
    }

    /// Returns a shared reference to the active [`WindowState`].
    #[must_use]
    pub fn active_window(&self) -> &WindowState {
        &self.windows[&self.active_window]
    }

    /// Returns a shared reference to a [`WindowState`] by ID.
    #[must_use]
    pub fn window(&self, id: WindowId) -> Option<&WindowState> {
        self.windows.get(&id)
    }

    /// Returns all open buffer IDs.
    pub fn buffer_ids(&self) -> impl Iterator<Item = BufferId> + '_ {
        self.buffers.keys().copied()
    }

    /// Returns all tab IDs and their window lists.
    #[must_use]
    pub const fn tabs(&self) -> &BTreeMap<TabId, Vec<WindowId>> {
        &self.tabs
    }

    /// Open tabpages in tabline order.
    #[must_use]
    pub fn tab_order(&self) -> &[TabId] {
        &self.tab_order
    }

    /// Returns whether vertical splits place the new window to the right (`splitright`).
    #[must_use]
    pub const fn splitright(&self) -> bool {
        self.splitright
    }

    /// Returns whether horizontal splits place the new window below (`splitbelow`).
    #[must_use]
    pub const fn splitbelow(&self) -> bool {
        self.splitbelow
    }

    /// Configures `splitright` and `splitbelow` defaults.
    pub const fn set_split_options(&mut self, splitright: bool, splitbelow: bool) {
        self.splitright = splitright;
        self.splitbelow = splitbelow;
    }

    /// Returns a shared reference to the editor's [`RegisterStore`].
    #[must_use]
    pub const fn registers(&self) -> &RegisterStore {
        &self.registers
    }

    /// Returns a mutable reference to the editor's [`RegisterStore`].
    pub const fn registers_mut(&mut self) -> &mut RegisterStore {
        &mut self.registers
    }

    /// Returns simultaneous mutable references to [`RegisterStore`] and [`Clipboard`].
    pub fn registers_and_clipboard(&mut self) -> (&mut RegisterStore, &mut dyn Clipboard) {
        (&mut self.registers, &mut *self.clipboard)
    }

    /// Enables or disables `unnamedplus` synchronization with the system clipboard.
    pub const fn set_unnamedplus(&mut self, enabled: bool) {
        self.registers.set_unnamedplus(enabled);
    }

    /// Builds a [`RegisterReadContext`] populated with current/alternate file names
    /// and caller-supplied modal register metadata.
    #[must_use]
    pub fn register_read_context<'a>(
        &'a self,
        last_search: Option<&'a str>,
        last_ex: Option<&'a str>,
        last_inserted: Option<&'a str>,
    ) -> RegisterReadContext<'a> {
        let current_file = self.active_buffer().path().and_then(|p| p.to_str());
        let alternate_file = self
            .active_window()
            .alternate_buffer
            .and_then(|id| self.buffers.get(&id))
            .and_then(|b| b.path())
            .and_then(|p| p.to_str());
        RegisterReadContext {
            current_file,
            alternate_file,
            last_search,
            last_ex,
            last_inserted,
        }
    }

    /// Writes a yank entry to [`RegisterStore`], syncing clipboard if configured.
    pub fn yank_to_register(&mut self, explicit: Option<RegisterName>, entry: RegisterEntry) {
        self.last_yank = Some(YankEvent {
            operator: YankOperator::Yank,
            register: explicit,
            entry: entry.clone(),
        });
        self.registers
            .write_yank(explicit, entry, &mut *self.clipboard);
    }

    /// Takes the last yank or delete written to a register since the previous
    /// call (for `TextYankPost`).
    pub fn take_yank_event(&mut self) -> Option<YankEvent> {
        self.last_yank.take()
    }

    /// Writes a delete/change entry to [`RegisterStore`], syncing clipboard if configured.
    pub fn delete_to_register(
        &mut self,
        explicit: Option<RegisterName>,
        entry: RegisterEntry,
        is_linewise_or_multiline: bool,
    ) {
        self.last_yank = Some(YankEvent {
            operator: YankOperator::Delete,
            register: explicit,
            entry: entry.clone(),
        });
        self.registers.write_delete(
            explicit,
            entry,
            is_linewise_or_multiline,
            &mut *self.clipboard,
        );
    }

    /// Reads a register entry, consulting the system clipboard when appropriate.
    pub fn read_register(
        &mut self,
        name: RegisterName,
        ctx: &RegisterReadContext<'_>,
    ) -> Option<RegisterEntry> {
        self.registers.read(name, &mut *self.clipboard, ctx)
    }

    /// Reads a register entry using automatically populated current/alternate file names
    /// from the editor alongside caller-supplied modal register metadata.
    pub fn read_register_with(
        &mut self,
        name: RegisterName,
        last_search: Option<&str>,
        last_ex: Option<&str>,
        last_inserted: Option<&str>,
    ) -> Option<RegisterEntry> {
        let current_file = self
            .buffers
            .get(&self.windows[&self.active_window].buffer_id)
            .and_then(|b| b.path())
            .and_then(|p| p.to_str());
        let alternate_file = self
            .windows
            .get(&self.active_window)
            .and_then(|w| w.alternate_buffer)
            .and_then(|id| self.buffers.get(&id))
            .and_then(|b| b.path())
            .and_then(|p| p.to_str());
        let ctx = RegisterReadContext {
            current_file,
            alternate_file,
            last_search,
            last_ex,
            last_inserted,
        };
        self.registers.read(name, &mut *self.clipboard, &ctx)
    }

    /// Sets a local (`'a'..='z'`, special) or global (`'A'..='Z'`, `'0'..='9'`) mark at the
    /// active cursor position.
    pub fn set_mark(&mut self, name: char) -> bool {
        let (row, byte_col) = self.cursor_row_byte_col();
        let bid = self.active_buffer_id();
        if name.is_ascii_uppercase() || name.is_ascii_digit() {
            let path = self.buffers[&bid].path().cloned();
            self.global_marks.insert(
                name,
                GlobalMark {
                    buffer_id: Some(bid),
                    path,
                    row,
                    byte_col,
                },
            );
            true
        } else {
            self.buffers
                .get_mut(&bid)
                .is_some_and(|buf| buf.set_mark(name, BufferPoint::new(row, byte_col)))
        }
    }

    /// Returns a global mark by name (`'A'..='Z'` or `'0'..='9'`), if set.
    #[must_use]
    pub fn global_mark(&self, name: char) -> Option<&GlobalMark> {
        self.global_marks.get(&name)
    }

    /// Iterates over all recorded global marks in name order.
    pub fn iter_global_marks(&self) -> impl Iterator<Item = (char, &GlobalMark)> {
        self.global_marks.iter().map(|(&name, mark)| (name, mark))
    }

    /// Inserts or updates a global mark directly (e.g. when restoring persisted state).
    pub fn set_global_mark(&mut self, name: char, mark: GlobalMark) {
        self.global_marks.insert(name, mark);
    }

    /// Jumps to a local, special, or global mark, switching or reopening files as needed.
    pub fn jump_to_mark(&mut self, name: char) -> Result<Option<BufferPoint>, IoError> {
        if name.is_ascii_uppercase() || name.is_ascii_digit() {
            let Some(gm) = self.global_marks.get(&name).cloned() else {
                return Ok(None);
            };
            self.record_jump();
            if let Some(bid) = gm.buffer_id
                && self.buffers.contains_key(&bid)
            {
                if bid != self.active_buffer_id() {
                    self.focus_buffer_in_active_window(bid);
                }
            } else if let Some(ref path) = gm.path {
                let opened_id = self.open_file(path)?;
                if let Some(stored) = self.global_marks.get_mut(&name) {
                    stored.buffer_id = Some(opened_id);
                }
            } else {
                return Ok(None);
            }
            let target_pt = BufferPoint::new(gm.row, gm.byte_col);
            let char_pos = self.active_buffer().point_to_char(target_pt);
            self.set_cursor(char_pos);
            let (actual_row, actual_col) = self.cursor_row_byte_col();
            return Ok(Some(BufferPoint::new(actual_row, actual_col)));
        }

        let bid = self.active_buffer_id();
        let Some(target_pt) = self.buffers[&bid].mark(name) else {
            return Ok(None);
        };
        self.record_jump();
        let char_pos = self.buffers[&bid].point_to_char(target_pt);
        self.set_cursor(char_pos);
        Ok(Some(target_pt))
    }

    /// Sets the active visual selection projected into [`RenderSnapshot`].
    pub fn set_visual_selection(&mut self, sel: Option<VisualSelectionSnapshot>) {
        self.visual_selection = sel;
    }

    /// Returns the active visual selection snapshot, if any.
    #[must_use]
    pub const fn visual_selection(&self) -> Option<&VisualSelectionSnapshot> {
        self.visual_selection.as_ref()
    }

    /// Returns the most recently computed or set layout content [`Rect`].
    #[must_use]
    pub const fn last_layout_area(&self) -> Rect {
        self.last_layout_area
    }

    /// Sets the layout content [`Rect`] used for window navigation and snapshots.
    pub const fn set_last_layout_area(&mut self, area: Rect) {
        self.last_layout_area = area;
    }

    /// Returns `true` if any open buffer has unsaved changes.
    #[must_use]
    pub fn any_dirty(&self) -> bool {
        self.buffers.values().any(Buffer::is_dirty)
    }

    /// Returns a shared reference to the editor's [`Clipboard`].
    #[must_use]
    pub fn clipboard(&self) -> &dyn Clipboard {
        &*self.clipboard
    }

    /// Returns a mutable reference to the editor's [`Clipboard`].
    pub fn clipboard_mut(&mut self) -> &mut dyn Clipboard {
        &mut *self.clipboard
    }

    /// Replaces the [`Clipboard`] backend (e.g., swapping in lazy `arboard` after Frame 1).
    pub fn set_clipboard(&mut self, clipboard: Box<dyn Clipboard>) {
        self.clipboard = clipboard;
    }

    /// Replaces the active floating window overlays.
    pub fn set_floats(&mut self, floats: Vec<FloatSnapshot>) {
        self.floats = floats;
    }

    /// Returns current floating window overlays.
    #[must_use]
    pub fn floats(&self) -> &[FloatSnapshot] {
        &self.floats
    }

    /// Allocates a unique [`FloatId`] for a plugin or overlay float.
    pub const fn alloc_float_id(&mut self) -> FloatId {
        let id = FloatId(self.next_float_id);
        self.next_float_id = self.next_float_id.saturating_add(1);
        id
    }

    /// Sets search match highlights and the focused match projected into [`RenderSnapshot`].
    pub fn set_search_highlights(
        &mut self,
        highlights: BTreeMap<BufferRow, Vec<(usize, usize)>>,
        current_match: Option<(BufferRow, usize, usize)>,
    ) {
        self.search_highlights = highlights;
        self.current_search_match = current_match;
    }

    /// Turns the yank flash on (`Some(duration)`, like `vim.hl.on_yank()`) or off.
    pub fn set_yank_highlight(&mut self, duration: Option<std::time::Duration>) {
        self.yank_flash_duration = duration.filter(|d| !d.is_zero());
        if self.yank_flash_duration.is_none() {
            self.yank_flash = None;
        }
    }

    /// Flashes the yanked text in the active buffer: byte ranges per row.
    pub fn flash_yank(&mut self, rows: BTreeMap<BufferRow, Vec<(usize, usize)>>) {
        let Some(duration) = self.yank_flash_duration else {
            return;
        };
        self.yank_flash = Some(YankFlash {
            buffer_id: self.active_buffer_id(),
            rows,
            until: std::time::Instant::now() + duration,
        });
    }

    /// Flashes the yanked chars `start..end` (end exclusive) of the active buffer.
    pub fn flash_yank_chars(&mut self, start: CharIdx, end: CharIdx) {
        if self.yank_flash_duration.is_none() {
            return;
        }
        let rope = self.active_buffer().rope();
        let start = start.0.min(rope.len_chars());
        let end = end.0.min(rope.len_chars());
        let mut rows = BTreeMap::new();
        if start < end {
            let first = rope.char_to_line(start);
            let last = rope.char_to_line(end - 1);
            for row in first..=last {
                let line_start = rope.line_to_char(row);
                let line = rope.line(row);
                let s = start.max(line_start) - line_start;
                let e = (end - line_start).min(line.len_chars());
                rows.insert(
                    BufferRow(row),
                    vec![(line.char_to_byte(s), line.char_to_byte(e))],
                );
            }
        }
        self.flash_yank(rows);
    }

    /// When the yank flash ends, if one is showing.
    #[must_use]
    pub fn yank_flash_deadline(&self) -> Option<std::time::Instant> {
        self.yank_flash.as_ref().map(|f| f.until)
    }

    /// Ends the yank flash once `now` is past its deadline; `true` if it ended.
    pub fn expire_yank_flash(&mut self, now: std::time::Instant) -> bool {
        if self.yank_flash.as_ref().is_some_and(|f| now >= f.until) {
            self.yank_flash = None;
            return true;
        }
        false
    }

    /// Clears all search match highlights from [`RenderSnapshot`].
    pub fn clear_search_highlights(&mut self) {
        self.search_highlights.clear();
        self.current_search_match = None;
    }

    /// Sets or clears the `inccommand=split` live `:substitute` preview projected into [`RenderSnapshot`].
    pub fn set_substitute_preview(&mut self, preview: Option<SubstitutePreviewSnapshot>) {
        self.substitute_preview = preview;
    }

    /// Sets or clears the interactive `:confirm` prompt projected into [`RenderSnapshot`].
    pub fn set_confirm_prompt(&mut self, prompt: Option<String>) {
        self.confirm_prompt = prompt;
    }

    /// Opens `path` (deduplicating symlinks/hardlinks via `(dev, ino)` when the file exists)
    /// and focuses it in the active window.
    pub fn open_file(&mut self, path: &Path) -> Result<BufferId, IoError> {
        if let Ok(identity) = io::file_identity(path)
            && let Some((&existing_id, _)) = self
                .buffers
                .iter()
                .find(|(_, b)| b.file_identity() == Some(identity))
        {
            self.focus_buffer_in_active_window(existing_id);
            return Ok(existing_id);
        }

        let buf = io::load_file(path)?;
        Ok(self.insert_and_focus_buffer(buf))
    }

    /// Loads `path` into a buffer without showing it in any window (a file an
    /// LSP rename changes). An already open file is returned as it is.
    pub fn open_file_hidden(&mut self, path: &Path) -> Result<BufferId, IoError> {
        if let Ok(identity) = io::file_identity(path)
            && let Some((&existing_id, _)) = self
                .buffers
                .iter()
                .find(|(_, b)| b.file_identity() == Some(identity))
        {
            return Ok(existing_id);
        }
        let buf = io::load_file(path)?;
        let id = BufferId(self.next_buffer_id);
        self.next_buffer_id = self.next_buffer_id.saturating_add(1);
        self.buffers.insert(id, buf);
        Ok(id)
    }

    /// Loads raw bytes (e.g. from piped `stdin`) into a buffer and focuses it.
    pub fn open_bytes(&mut self, bytes: &[u8], path: Option<PathBuf>) -> BufferId {
        let mut buf = io::load_bytes(bytes);
        buf.set_path(path);
        self.insert_and_focus_buffer(buf)
    }

    /// Creates a new buffer from text, focuses it, and returns its [`BufferId`].
    pub fn open_text(&mut self, text: &str, path: Option<PathBuf>) -> BufferId {
        let mut buf = Buffer::from_text(text);
        buf.set_path(path);
        buf.mark_saved();
        self.insert_and_focus_buffer(buf)
    }

    /// Switches the active window to an existing [`BufferId`] if it exists.
    pub fn switch_buffer(&mut self, id: BufferId) -> bool {
        if !self.buffers.contains_key(&id) {
            return false;
        }
        self.focus_buffer_in_active_window(id);
        true
    }

    /// Cycles the active window to the next open buffer in ID order (`:bnext`).
    pub fn next_buffer(&mut self) -> BufferId {
        let cur = self.active_buffer_id();
        let ids: Vec<BufferId> = self.buffers.keys().copied().collect();
        if ids.is_empty() {
            return cur;
        }
        let pos = ids.iter().position(|&id| id == cur).unwrap_or(0);
        let next_id = ids[(pos + 1) % ids.len()];
        self.focus_buffer_in_active_window(next_id);
        next_id
    }

    /// Cycles the active window to the previous open buffer in ID order (`:bprev`).
    pub fn prev_buffer(&mut self) -> BufferId {
        let cur = self.active_buffer_id();
        let ids: Vec<BufferId> = self.buffers.keys().copied().collect();
        if ids.is_empty() {
            return cur;
        }
        let pos = ids.iter().position(|&id| id == cur).unwrap_or(0);
        let prev_id = ids[(pos + ids.len() - 1) % ids.len()];
        self.focus_buffer_in_active_window(prev_id);
        prev_id
    }

    /// Deletes buffer `id` while preserving open splits and tabs (`:bdelete`).
    ///
    /// Refuses dirty buffers unless `force` is `true`. Any windows displaying `id`
    /// switch to another open buffer (or a fresh scratch buffer if `id` was the last buffer).
    pub fn delete_buffer(&mut self, id: BufferId, force: bool) -> Result<(), IoError> {
        let Some(buf) = self.buffers.get(&id) else {
            return Err(IoError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "E516: No buffers were deleted",
            )));
        };
        if !force && buf.is_dirty() {
            return Err(IoError::Io(std::io::Error::other(
                "E89: No write since last change for buffer (add ! to override)",
            )));
        }

        let fallback_id = if let Some(&other_id) = self.buffers.keys().find(|&&bid| bid != id) {
            other_id
        } else {
            let new_id = BufferId(self.next_buffer_id);
            self.next_buffer_id = self.next_buffer_id.saturating_add(1);
            self.buffers.insert(new_id, Buffer::new());
            new_id
        };

        for win in self.windows.values_mut() {
            if win.alternate_buffer == Some(id) {
                win.alternate_buffer = None;
            }
            if win.buffer_id == id {
                let replacement = win
                    .alternate_buffer
                    .filter(|&alt| alt != id && self.buffers.contains_key(&alt))
                    .unwrap_or(fallback_id);
                win.buffer_id = replacement;
                win.cursor = CharIdx(0);
                win.top_visual_row = VisualRow(0);
                win.left_col = DisplayCol(0);
                if let Some(target_buf) = self.buffers.get(&replacement) {
                    rebuild_window_display_map(win, target_buf);
                    ensure_cursor_visible_in_window(win, target_buf);
                }
            }
        }

        self.buffers.remove(&id);
        self.refresh_diff_cache();
        Ok(())
    }

    /// Reloads buffer `id` from its bound disk path (`:e!` / `autoread`).
    ///
    /// Returns `Ok(false)` if `id` does not exist or has no bound path.
    pub fn reload_buffer_from_disk(&mut self, id: BufferId) -> Result<bool, IoError> {
        let Some(path) = self.buffers.get(&id).and_then(|b| b.path()).cloned() else {
            return Ok(false);
        };
        let reloaded = io::load_file(&path)?;
        if let Some(buf) = self.buffers.get_mut(&id) {
            buf.replace_from_disk(reloaded);
        }
        self.sync_windows_for_buffer(id);
        self.refresh_diff_cache();
        Ok(true)
    }

    /// Updates open buffer path and file identity when a file is renamed on disk.
    pub fn rename_open_buffer_path(&mut self, old_path: &Path, new_path: &Path) {
        let new_identity = io::file_identity(new_path).ok();
        for buf in self.buffers.values_mut() {
            if buf.path().is_some_and(|p| p == old_path) {
                buf.set_path(Some(new_path.to_path_buf()));
                buf.set_file_identity(new_identity);
            }
        }
        for gm in self.global_marks.values_mut() {
            if gm.path.as_deref() == Some(old_path) {
                gm.path = Some(new_path.to_path_buf());
            }
        }
    }

    /// Saves the active buffer atomically to `path` (or its bound path if `None`).
    pub fn save_active(&mut self, path: Option<&Path>, force: bool) -> Result<PathBuf, IoError> {
        let bid = self.active_buffer_id();
        let buf = self
            .buffers
            .get_mut(&bid)
            .expect("active buffer must exist");
        io::save_file(buf, path, force)
    }

    /// Commits a [`Transaction`] to the active buffer, updates the cursor, and syncs
    /// the active window's [`DisplayMap`] and scroll offset.
    pub fn commit_active(&mut self, tx: Transaction) -> Result<Vec<InputEdit>, TxError> {
        let bid = self.active_buffer_id();
        self.commit_buffer(bid, tx)
    }

    /// Commits a [`Transaction`] to `buffer_id` and updates affected windows.
    pub fn commit_buffer(
        &mut self,
        buffer_id: BufferId,
        tx: Transaction,
    ) -> Result<Vec<InputEdit>, TxError> {
        let mut tx = tx;
        if let Some((origin_buffer, origin)) = self.undo_origin
            && origin_buffer == buffer_id
        {
            // Only the command's first change starts where the command
            // started; later undo blocks (e.g. after a cursor move in Insert
            // mode) keep their own starting cursor, as in Neovim.
            tx.cursor_before = Some(origin);
            self.undo_origin = None;
        }
        let cursor_after = tx.cursor_after;
        let edits = {
            let buf = self
                .buffers
                .get_mut(&buffer_id)
                .ok_or(TxError::OutOfBounds { offset: 0, len: 0 })?;
            buf.commit(tx)?
        };

        let old_top = self.windows[&self.active_window].top_visual_row;
        let active_wid = self.active_window;
        let max_char = self.buffers[&buffer_id].len_chars();
        if let Some(win) = self.windows.get_mut(&active_wid)
            && win.buffer_id == buffer_id
            && let Some(c) = cursor_after
        {
            win.cursor = CharIdx(c.0.min(max_char));
        }

        self.sync_windows_for_buffer(buffer_id);
        if self.windows[&self.active_window].buffer_id == buffer_id {
            self.sync_scrollbind_from_active(old_top);
        }
        self.refresh_diff_cache();
        Ok(edits)
    }

    /// Marks the active window's cursor as the start of a user command.
    ///
    /// The next change committed to the active buffer before
    /// [`EditorState::clear_undo_origin`] records this position as its undo
    /// cursor, so undo returns the cursor to where the command started
    /// (Neovim 0.13 `undo`), not to where the change happened.
    pub fn set_undo_origin(&mut self) {
        self.undo_origin = Some((self.active_buffer_id(), self.cursor()));
    }

    /// Ends the command started by [`EditorState::set_undo_origin`].
    pub const fn clear_undo_origin(&mut self) {
        self.undo_origin = None;
    }

    /// Undoes the latest entry on the active buffer and updates cursor/display map.
    pub fn undo_active(&mut self) -> Result<Option<UndoOutcome>, TxError> {
        let old_top = self.windows[&self.active_window].top_visual_row;
        let bid = self.active_buffer_id();
        let outcome = {
            let buf = self
                .buffers
                .get_mut(&bid)
                .expect("active buffer must exist");
            buf.undo()?
        };
        if let Some(ref out) = outcome {
            let max_char = self.buffers[&bid].len_chars();
            if let Some(c) = out.cursor
                && let Some(win) = self.windows.get_mut(&self.active_window)
            {
                win.cursor = CharIdx(c.0.min(max_char));
            }
            self.sync_windows_for_buffer(bid);
            self.sync_scrollbind_from_active(old_top);
            self.refresh_diff_cache();
        }
        Ok(outcome)
    }

    /// Redoes the latest undone entry on the active buffer and updates cursor/display map.
    pub fn redo_active(&mut self) -> Result<Option<UndoOutcome>, TxError> {
        let old_top = self.windows[&self.active_window].top_visual_row;
        let bid = self.active_buffer_id();
        let outcome = {
            let buf = self
                .buffers
                .get_mut(&bid)
                .expect("active buffer must exist");
            buf.redo()?
        };
        if let Some(ref out) = outcome {
            let max_char = self.buffers[&bid].len_chars();
            if let Some(c) = out.cursor
                && let Some(win) = self.windows.get_mut(&self.active_window)
            {
                win.cursor = CharIdx(c.0.min(max_char));
            }
            self.sync_windows_for_buffer(bid);
            self.sync_scrollbind_from_active(old_top);
            self.refresh_diff_cache();
        }
        Ok(outcome)
    }

    /// Allocates a new [`crate::tx::UndoGroupId`] on the active buffer.
    pub fn next_active_undo_group_id(&mut self) -> crate::tx::UndoGroupId {
        let bid = self.active_buffer_id();
        self.buffers
            .get_mut(&bid)
            .expect("active buffer must exist")
            .next_undo_group_id()
    }

    /// Returns the cursor character index in the active window.
    #[must_use]
    pub fn cursor(&self) -> CharIdx {
        self.windows[&self.active_window].cursor
    }

    /// Sets the active window's cursor (clamped to `buffer.len_chars()`) and ensures visibility.
    pub fn set_cursor(&mut self, pos: CharIdx) {
        let bid = self.active_buffer_id();
        let max_char = self.buffers[&bid].len_chars();
        let clamped = CharIdx(pos.0.min(max_char));
        let win = self.windows.get_mut(&self.active_window).unwrap();
        let old_top = win.top_visual_row;
        win.cursor = clamped;
        let buf = &self.buffers[&bid];
        rebuild_window_display_map(win, buf);
        ensure_cursor_visible_in_window(win, buf);
        self.sync_scrollbind_from_active(old_top);
    }

    /// Returns the active cursor as `(BufferRow, byte_col_within_line)`.
    #[must_use]
    pub fn cursor_row_byte_col(&self) -> (BufferRow, usize) {
        let win = &self.windows[&self.active_window];
        let buf = &self.buffers[&win.buffer_id];
        cursor_row_byte_col_for(win.cursor, buf)
    }

    /// Updates the active window's text viewport `(cols, rows)`, rebuilding its [`DisplayMap`]
    /// and adjusting scroll offsets to keep the cursor visible.
    pub fn set_viewport(&mut self, cols: u16, rows: u16) {
        let bid = self.active_buffer_id();
        let win = self.windows.get_mut(&self.active_window).unwrap();
        let old_top = win.top_visual_row;
        win.viewport = (cols, rows);
        let buf = &self.buffers[&bid];
        rebuild_window_display_map(win, buf);
        ensure_cursor_visible_in_window(win, buf);
        self.sync_scrollbind_from_active(old_top);
    }

    /// Toggles soft-wrap on the active window and returns the new `wrap` value.
    pub fn toggle_wrap(&mut self) -> bool {
        let bid = self.active_buffer_id();
        let win = self.windows.get_mut(&self.active_window).unwrap();
        let old_top = win.top_visual_row;
        win.options.wrap = !win.options.wrap;
        let new_val = win.options.wrap;
        let buf = &self.buffers[&bid];
        rebuild_window_display_map(win, buf);
        ensure_cursor_visible_in_window(win, buf);
        self.sync_scrollbind_from_active(old_top);
        new_val
    }

    /// Replaces the active window's [`WindowOptions`] and refreshes its [`DisplayMap`].
    pub fn set_window_options(&mut self, options: WindowOptions) {
        let bid = self.active_buffer_id();
        let win = self.windows.get_mut(&self.active_window).unwrap();
        let old_top = win.top_visual_row;
        win.options = options;
        let buf = &self.buffers[&bid];
        rebuild_window_display_map(win, buf);
        ensure_cursor_visible_in_window(win, buf);
        self.sync_scrollbind_from_active(old_top);
    }

    /// Returns a mutable reference to the active window's [`WindowOptions`].
    ///
    /// Callers should synchronize viewports afterward if wrapping or `tabstop` changed.
    pub fn window_options_mut(&mut self) -> &mut WindowOptions {
        &mut self
            .windows
            .get_mut(&self.active_window)
            .expect("active window must exist")
            .options
    }

    /// Updates default [`WindowOptions`] used for newly created windows and applies them
    /// to the active window.
    pub fn apply_default_options(&mut self, options: WindowOptions) {
        self.default_options = options.clone();
        self.set_window_options(options);
    }

    /// Splits the active window along `axis`, cloning buffer/cursor/options into the new window
    /// and focusing the new window.
    pub fn split_active(&mut self, axis: SplitAxis, place_second: bool) -> WindowId {
        let new_id = self.clone_active_window();
        let tab = self
            .tab_pages
            .get_mut(&self.active_tab)
            .expect("active tab must exist");
        let _ = tab
            .root
            .split_window(self.active_window, new_id, axis, place_second);
        tab.active_window = new_id;
        self.set_active_window(new_id);
        self.sync_tabs_cache_for(self.active_tab);
        self.refresh_diff_cache();
        new_id
    }

    /// Opens a new window of `kind` showing the active buffer and focuses it.
    ///
    /// Where it goes follows [`WindowPlacement`]: a new tabpage after the
    /// current one (`:tab split`), or a split along `axis` like
    /// [`Self::split_active`].
    pub fn open_window(
        &mut self,
        kind: WindowKind,
        axis: SplitAxis,
        place_second: bool,
    ) -> WindowId {
        match self.window_placement.mode_for(kind) {
            WindowOpen::Split => self.split_active(axis, place_second),
            WindowOpen::Tab => self.tab_split_active(),
        }
    }

    /// Opens the active buffer in a new window in a new tabpage after the
    /// current one and focuses it (`:tab split`).
    pub fn tab_split_active(&mut self) -> WindowId {
        let win_id = self.clone_active_window();
        self.insert_tab_after_active(win_id);
        win_id
    }

    /// Creates a window that copies the active one (buffer, cursor, scroll,
    /// options, jump list) without placing it in any tabpage.
    fn clone_active_window(&mut self) -> WindowId {
        let new_id = WindowId(self.next_window_id);
        self.next_window_id = self.next_window_id.saturating_add(1);

        let cur = &self.windows[&self.active_window];
        let mut new_win =
            WindowState::new(new_id, cur.buffer_id, cur.options.clone(), cur.viewport);
        new_win.alternate_buffer = cur.alternate_buffer;
        new_win.cursor = cur.cursor;
        new_win.top_visual_row = cur.top_visual_row;
        new_win.left_col = cur.left_col;
        new_win.jumplist = cur.jumplist.clone();
        if let Some(buf) = self.buffers.get(&new_win.buffer_id) {
            rebuild_window_display_map(&mut new_win, buf);
        }
        self.windows.insert(new_id, new_win);
        new_id
    }

    /// Puts `win_id` alone in a new tabpage right after the active one and
    /// focuses it.
    fn insert_tab_after_active(&mut self, win_id: WindowId) -> TabId {
        let tab_id = TabId(self.next_tab_id);
        self.next_tab_id = self.next_tab_id.saturating_add(1);
        self.tab_pages.insert(tab_id, TabPage::new(tab_id, win_id));
        if let Some(pos) = self.tab_order.iter().position(|&id| id == self.active_tab) {
            self.tab_order.insert(pos + 1, tab_id);
        } else {
            self.tab_order.push(tab_id);
        }
        self.tabs.insert(tab_id, vec![win_id]);

        self.active_tab = tab_id;
        self.set_active_window(win_id);
        self.refresh_diff_cache();
        tab_id
    }

    /// Closes the active window (or active tab if it has 1 window and other tabs remain).
    ///
    /// Returns `Err(LayoutError::CannotCloseLastWindow)` when closing the last window of the
    /// last tabpage (`E444`).
    pub fn close_active_window(&mut self) -> Result<WindowId, LayoutError> {
        let tab = self
            .tab_pages
            .get_mut(&self.active_tab)
            .expect("active tab must exist");
        match tab.root.close_window(self.active_window) {
            Ok(next_focus) => {
                let closed_id = self.active_window;
                tab.active_window = next_focus;
                self.set_active_window(next_focus);
                self.windows.remove(&closed_id);
                self.sync_tabs_cache_for(self.active_tab);
                self.refresh_diff_cache();
                Ok(next_focus)
            }
            Err(LayoutError::CannotCloseLastWindow) => {
                if self.tab_order.len() > 1 {
                    let _ = self.close_tab()?;
                    Ok(self.active_window)
                } else {
                    Err(LayoutError::CannotCloseLastWindow)
                }
            }
            Err(err) => Err(err),
        }
    }

    /// Closes all other windows in the active tabpage (`<C-w>o` / `:only`), returning closed IDs.
    pub fn only_active_window(&mut self) -> Vec<WindowId> {
        let tab = self
            .tab_pages
            .get_mut(&self.active_tab)
            .expect("active tab must exist");
        let closed = tab.root.only_window(self.active_window);
        for wid in &closed {
            self.windows.remove(wid);
        }
        self.sync_tabs_cache_for(self.active_tab);
        self.refresh_diff_cache();
        closed
    }

    /// Moves focus to the nearest neighbor window in `dir` within `area`.
    pub fn focus_window_direction(&mut self, dir: NavDirection, area: Rect) -> Option<WindowId> {
        let tab = &self.tab_pages[&self.active_tab];
        let target = tab.root.navigate(self.active_window, dir, area)?;
        self.focus_window(target);
        Some(target)
    }

    /// Cycles focus across windows in the active tabpage (`<C-w>w` / `<C-w>W`).
    pub fn focus_window_cycle(&mut self, forward: bool) -> Option<WindowId> {
        let tab = &self.tab_pages[&self.active_tab];
        let target = tab.root.cycle_window(self.active_window, forward)?;
        self.focus_window(target);
        Some(target)
    }

    /// Focuses `id` (switching tabpages if `id` belongs to another tab).
    pub fn focus_window(&mut self, id: WindowId) -> bool {
        if !self.windows.contains_key(&id) {
            return false;
        }
        if let Some((&tab_id, _)) = self
            .tab_pages
            .iter()
            .find(|(_, tp)| tp.root.contains_window(id))
        {
            self.active_tab = tab_id;
            if let Some(tp) = self.tab_pages.get_mut(&tab_id) {
                tp.active_window = id;
            }
            self.set_active_window(id);
            self.refresh_diff_cache();
            true
        } else {
            false
        }
    }

    /// Makes `id` the active window and records it in the focus history.
    fn set_active_window(&mut self, id: WindowId) {
        self.active_window = id;
        let windows = &self.windows;
        self.window_mru.record(id, |w| windows.contains_key(&w));
    }

    /// Windows from most to least recently focused, across all tabpages.
    #[must_use]
    pub fn recent_windows(&self) -> &[WindowId] {
        self.window_mru.order()
    }

    /// Focuses the previously used window in any tabpage, like Alt+Tab
    /// (`window.switch_recent`, `<S-Tab>`). Presses within
    /// [`crate::window_mru::SWITCH_CHAIN_TIMEOUT`] of each other go further
    /// back; `now` is the time of the press. Returns the focused window, or
    /// `None` when no other window is open.
    pub fn switch_recent_window(&mut self, now: std::time::Instant) -> Option<WindowId> {
        let tab_pages = &self.tab_pages;
        let target = self
            .window_mru
            .switch_target(self.active_window, now, |w| {
                tab_pages.values().any(|tp| tp.root.contains_window(w))
            })?;
        self.focus_window(target).then_some(target)
    }

    /// Resizes the nearest ancestor split along `axis` containing the active window.
    pub fn resize_active_window(&mut self, axis: SplitAxis, delta_permille: i16) -> bool {
        let tab = self
            .tab_pages
            .get_mut(&self.active_tab)
            .expect("active tab must exist");
        tab.root
            .resize_split(self.active_window, axis, delta_permille)
    }

    /// Equalizes all split ratios in the active tabpage (`<C-w>=`).
    pub fn equalize_windows(&mut self) {
        let tab = self
            .tab_pages
            .get_mut(&self.active_tab)
            .expect("active tab must exist");
        tab.root.equalize();
    }

    /// Opens a new tabpage containing a fresh empty buffer and focuses it.
    pub fn new_tab(&mut self) -> TabId {
        let buf_id = BufferId(self.next_buffer_id);
        self.next_buffer_id = self.next_buffer_id.saturating_add(1);
        self.buffers.insert(buf_id, Buffer::new());

        let win_id = WindowId(self.next_window_id);
        self.next_window_id = self.next_window_id.saturating_add(1);
        let mut win = WindowState::new(win_id, buf_id, self.default_options.clone(), (80, 24));
        rebuild_window_display_map(&mut win, &self.buffers[&buf_id]);
        self.windows.insert(win_id, win);
        self.insert_tab_after_active(win_id)
    }

    /// Closes the active tabpage and switches to an adjacent tabpage.
    ///
    /// Returns `Err(LayoutError::CannotCloseLastWindow)` if only one tabpage remains.
    pub fn close_tab(&mut self) -> Result<TabId, LayoutError> {
        if self.tab_order.len() <= 1 {
            return Err(LayoutError::CannotCloseLastWindow);
        }
        let pos = self
            .tab_order
            .iter()
            .position(|&id| id == self.active_tab)
            .unwrap_or(0);
        let old_tab_id = self.tab_order.remove(pos);
        self.tabs.remove(&old_tab_id);
        if let Some(old_tab) = self.tab_pages.remove(&old_tab_id) {
            for wid in old_tab.root.window_ids() {
                self.windows.remove(&wid);
            }
        }
        let new_pos = pos.min(self.tab_order.len() - 1);
        let next_tab_id = self.tab_order[new_pos];
        self.active_tab = next_tab_id;
        self.set_active_window(self.tab_pages[&next_tab_id].active_window);
        self.refresh_diff_cache();
        Ok(next_tab_id)
    }

    /// Switches to the next tabpage (`gt`), wrapping around.
    pub fn next_tab(&mut self) -> TabId {
        if self.tab_order.is_empty() {
            return self.active_tab;
        }
        let pos = self
            .tab_order
            .iter()
            .position(|&id| id == self.active_tab)
            .unwrap_or(0);
        let next_id = self.tab_order[(pos + 1) % self.tab_order.len()];
        let _ = self.switch_tab(next_id);
        next_id
    }

    /// Switches to the previous tabpage (`gT`), wrapping around.
    pub fn prev_tab(&mut self) -> TabId {
        if self.tab_order.is_empty() {
            return self.active_tab;
        }
        let pos = self
            .tab_order
            .iter()
            .position(|&id| id == self.active_tab)
            .unwrap_or(0);
        let prev_id = self.tab_order[(pos + self.tab_order.len() - 1) % self.tab_order.len()];
        let _ = self.switch_tab(prev_id);
        prev_id
    }

    /// Switches focus to `id` if that tabpage exists.
    pub fn switch_tab(&mut self, id: TabId) -> bool {
        let Some(tp) = self.tab_pages.get(&id) else {
            return false;
        };
        let win_id = tp.active_window;
        self.active_tab = id;
        self.set_active_window(win_id);
        self.refresh_diff_cache();
        true
    }

    /// Returns the number of open tabpages.
    #[must_use]
    pub fn tab_count(&self) -> usize {
        self.tab_order.len()
    }

    /// Returns the number of windows in the active tabpage.
    #[must_use]
    pub fn active_tab_window_count(&self) -> usize {
        self.tab_pages[&self.active_tab].root.window_ids().len()
    }

    /// Returns a shared reference to the global [`QuickfixList`].
    #[must_use]
    pub const fn quickfix(&self) -> &QuickfixList {
        &self.quickfix
    }

    /// Returns a mutable reference to the global [`QuickfixList`].
    pub const fn quickfix_mut(&mut self) -> &mut QuickfixList {
        &mut self.quickfix
    }

    /// Returns a shared reference to the active window's location list.
    #[must_use]
    pub fn active_loclist(&self) -> &QuickfixList {
        &self.windows[&self.active_window].loclist
    }

    /// Returns a mutable reference to the active window's location list.
    pub fn active_loclist_mut(&mut self) -> &mut QuickfixList {
        &mut self
            .windows
            .get_mut(&self.active_window)
            .expect("active window must exist")
            .loclist
    }

    /// Opens or refreshes a bottom horizontal quickfix/location-list split (`:copen` / `:lopen`).
    pub fn open_quickfix_window(&mut self, kind: QfWindowKind) -> WindowId {
        let origin_win = match kind {
            QfWindowKind::Quickfix => self.active_window,
            QfWindowKind::Location(w) if self.windows.contains_key(&w) => w,
            QfWindowKind::Location(_) => self.active_window,
        };
        let entries: Vec<QuickfixEntry> = match kind {
            QfWindowKind::Quickfix => self.quickfix.entries().to_vec(),
            QfWindowKind::Location(_) => self
                .windows
                .get(&origin_win)
                .map_or_else(Vec::new, |w| w.loclist.entries().to_vec()),
        };

        let qf_buf = format_quickfix_buffer(&entries);
        let qf_buf_id = BufferId(self.next_buffer_id);
        self.next_buffer_id = self.next_buffer_id.saturating_add(1);
        self.buffers.insert(qf_buf_id, qf_buf);

        if let Some(qf_win_id) = self.find_quickfix_window(kind) {
            let old_buf_id = self.windows[&qf_win_id].buffer_id;
            let preserved_origin = if origin_win == qf_win_id {
                self.windows[&qf_win_id].qf_origin_window
            } else {
                Some(origin_win)
            };
            self.focus_window(qf_win_id);
            if let Some(win) = self.windows.get_mut(&qf_win_id) {
                win.buffer_id = qf_buf_id;
                win.cursor = CharIdx(0);
                win.top_visual_row = VisualRow(0);
                win.left_col = DisplayCol(0);
                win.qf_origin_window = preserved_origin;
                rebuild_window_display_map(win, &self.buffers[&qf_buf_id]);
            }
            if !self.windows.values().any(|w| w.buffer_id == old_buf_id) {
                self.buffers.remove(&old_buf_id);
            }
            return qf_win_id;
        }

        let qf_win_id = self.open_window(WindowKind::List, SplitAxis::Horizontal, true);
        if let Some(win) = self.windows.get_mut(&qf_win_id) {
            win.buffer_id = qf_buf_id;
            win.alternate_buffer = None;
            win.cursor = CharIdx(0);
            win.top_visual_row = VisualRow(0);
            win.left_col = DisplayCol(0);
            win.qf_kind = Some(kind);
            win.qf_origin_window = Some(origin_win);
            rebuild_window_display_map(win, &self.buffers[&qf_buf_id]);
        }
        qf_win_id
    }

    /// The open quickfix or location-list window of `kind`: in the active tab
    /// when lists open as splits (Vim), in any tab when they open in tabs.
    fn find_quickfix_window(&self, kind: QfWindowKind) -> Option<WindowId> {
        let is_match = |wid: &WindowId| self.windows.get(wid).and_then(|w| w.qf_kind) == Some(kind);
        match self.window_placement.mode_for(WindowKind::List) {
            WindowOpen::Split => self.tab_pages[&self.active_tab]
                .root
                .window_ids()
                .into_iter()
                .find(is_match),
            WindowOpen::Tab => self.windows.keys().copied().find(is_match),
        }
    }

    /// Closes the open quickfix or location-list window (`:cclose` /
    /// `:lclose`): the one in the active tab when lists open as splits, in any
    /// tab when they open in tabs. Focus goes back to the window the list was
    /// opened from when it still exists.
    pub fn close_quickfix_window(&mut self, kind: QfWindowKind) -> bool {
        let Some(qf_win_id) = self.find_quickfix_window(kind) else {
            return false;
        };
        let origin = self.windows[&qf_win_id].qf_origin_window;
        let qf_buf_id = self.windows[&qf_win_id].buffer_id;
        let Some(tab_id) = self.tab_of_window(qf_win_id) else {
            return false;
        };
        let alone_in_tab = self.tab_pages[&tab_id].root.window_ids().len() == 1;
        if alone_in_tab {
            if self.tab_order.len() <= 1 {
                return false;
            }
            self.switch_tab(tab_id);
            if self.close_tab().is_err() {
                return false;
            }
            if let Some(origin) = origin.filter(|&id| id != qf_win_id) {
                self.focus_window(origin);
            }
        } else {
            let tab = self
                .tab_pages
                .get_mut(&tab_id)
                .expect("tab of window exists");
            let Ok(fallback) = tab.root.close_window(qf_win_id) else {
                return false;
            };
            let next_focus = origin
                .filter(|&id| id != qf_win_id && tab.root.contains_window(id))
                .unwrap_or(fallback);
            tab.active_window = next_focus;
            self.windows.remove(&qf_win_id);
            self.sync_tabs_cache_for(tab_id);
            if tab_id == self.active_tab {
                self.set_active_window(next_focus);
            }
        }
        if !self.windows.values().any(|w| w.buffer_id == qf_buf_id) {
            self.buffers.remove(&qf_buf_id);
        }
        self.refresh_diff_cache();
        true
    }

    /// The tabpage that holds window `id`.
    #[must_use]
    pub fn tab_of_window(&self, id: WindowId) -> Option<TabId> {
        self.tab_pages
            .iter()
            .find(|(_, tp)| tp.root.contains_window(id))
            .map(|(&tab_id, _)| tab_id)
    }

    /// Jumps to `entry` in the active window, recording the origin in the jump list.
    pub fn jump_to_quickfix_entry(&mut self, entry: &QuickfixEntry) -> Result<(), IoError> {
        self.record_jump();
        if let Some(bid) = entry.buffer_id
            && self.buffers.contains_key(&bid)
        {
            if bid != self.active_buffer_id() {
                self.focus_buffer_in_active_window(bid);
            }
        } else if !entry.path.as_os_str().is_empty() {
            let _ = self.open_file(&entry.path)?;
        }
        let target_pt = BufferPoint::new(entry.row, entry.col);
        let char_pos = self.active_buffer().point_to_char(target_pt);
        self.set_cursor(char_pos);
        Ok(())
    }

    /// Records the active window's current position in its [`JumpList`] and updates
    /// the `'\''` and `` '`' `` marks on the active buffer.
    pub fn record_jump(&mut self) {
        let win_id = self.active_window;
        let (row, byte_col) = self.cursor_row_byte_col();
        let bid = self.windows[&win_id].buffer_id;
        let path = self.buffers[&bid].path().cloned();
        if let Some(win) = self.windows.get_mut(&win_id) {
            win.jumplist.push(JumpEntry {
                buffer_id: bid,
                path,
                row,
                byte_col,
            });
        }
        if let Some(buf) = self.buffers.get_mut(&bid) {
            let pt = BufferPoint::new(row, byte_col);
            buf.set_mark('\'', pt);
            buf.set_mark('`', pt);
        }
    }

    /// Steps backward in the active window's [`JumpList`] (`<C-o>`).
    pub fn jump_back(&mut self) -> Result<bool, IoError> {
        let win_id = self.active_window;
        let (row, byte_col) = self.cursor_row_byte_col();
        let bid = self.windows[&win_id].buffer_id;
        let path = self.buffers[&bid].path().cloned();
        let current = JumpEntry {
            buffer_id: bid,
            path,
            row,
            byte_col,
        };
        let target = self
            .windows
            .get_mut(&win_id)
            .and_then(|w| w.jumplist.jump_back(current));
        let Some(target) = target else {
            return Ok(false);
        };
        self.apply_jump_target(&target)?;
        Ok(true)
    }

    /// Steps forward in the active window's [`JumpList`] (`<C-i>`).
    pub fn jump_forward(&mut self) -> Result<bool, IoError> {
        let target = self
            .windows
            .get_mut(&self.active_window)
            .and_then(|w| w.jumplist.jump_forward());
        let Some(target) = target else {
            return Ok(false);
        };
        self.apply_jump_target(&target)?;
        Ok(true)
    }

    fn apply_jump_target(&mut self, target: &JumpEntry) -> Result<(), IoError> {
        if self.buffers.contains_key(&target.buffer_id) {
            if target.buffer_id != self.active_buffer_id() {
                self.focus_buffer_in_active_window(target.buffer_id);
            }
        } else if let Some(ref path) = target.path {
            let _ = self.open_file(path)?;
        }
        let target_pt = BufferPoint::new(target.row, target.byte_col);
        let char_pos = self.active_buffer().point_to_char(target_pt);
        self.set_cursor(char_pos);
        Ok(())
    }

    /// Enables or disables `scrollbind` on `win_id`.
    pub fn set_window_scrollbind(&mut self, win_id: WindowId, enabled: bool) {
        if let Some(win) = self.windows.get_mut(&win_id) {
            win.scrollbind = enabled;
        }
    }

    /// Scrolls the active window vertically by `delta` visual rows and propagates
    /// to sibling `scrollbind` windows.
    pub fn scroll_active_vertical(&mut self, delta: isize) -> VisualRow {
        let win = self
            .windows
            .get_mut(&self.active_window)
            .expect("active window must exist");
        let old_top = win.top_visual_row;
        let max_top = win.display_map.visual_line_count().saturating_sub(1);
        let next_top = (old_top.0 as isize + delta).clamp(0, max_top as isize) as usize;
        win.top_visual_row = VisualRow(next_top);
        self.sync_scrollbind_from_active(old_top);
        VisualRow(next_top)
    }

    /// Sets the active window's `top_visual_row` (clamped) and propagates `scrollbind`.
    pub fn set_active_top_visual_row(&mut self, top: VisualRow) -> VisualRow {
        let win = self
            .windows
            .get_mut(&self.active_window)
            .expect("active window must exist");
        let old_top = win.top_visual_row;
        let max_top = win.display_map.visual_line_count().saturating_sub(1);
        let clamped = VisualRow(top.0.min(max_top));
        win.top_visual_row = clamped;
        self.sync_scrollbind_from_active(old_top);
        clamped
    }

    /// Scrolls `win_id` vertically by `delta` visual rows and propagates `scrollbind` if enabled.
    pub fn scroll_window_vertical(&mut self, win_id: WindowId, delta: isize) -> Option<VisualRow> {
        let win = self.windows.get_mut(&win_id)?;
        let old_top = win.top_visual_row;
        let max_top = win.display_map.visual_line_count().saturating_sub(1);
        let next_top = (old_top.0 as isize + delta).clamp(0, max_top as isize) as usize;
        win.top_visual_row = VisualRow(next_top);
        self.sync_scrollbind_from_window(win_id, old_top);
        Some(VisualRow(next_top))
    }

    /// Enables `diff_mode` and `scrollbind` on `left` and `right` windows and refreshes diff cache.
    pub fn enable_diff_pair(&mut self, left: WindowId, right: WindowId) {
        if let Some(w) = self.windows.get_mut(&left) {
            w.diff_mode = true;
            w.scrollbind = true;
        }
        if let Some(w) = self.windows.get_mut(&right) {
            w.diff_mode = true;
            w.scrollbind = true;
        }
        self.refresh_diff_cache();
    }

    /// Enables or disables `diff_mode` (and `scrollbind`) on the active window (`:diffthis` / `:diffoff`).
    pub fn set_active_diff(&mut self, enabled: bool) {
        if let Some(win) = self.windows.get_mut(&self.active_window) {
            win.diff_mode = enabled;
            win.scrollbind = enabled;
        }
        self.refresh_diff_cache();
    }

    /// Disables `diff_mode` and `scrollbind` across all windows in the active tab (`:diffoff!`).
    pub fn diffoff_tab(&mut self) {
        let wids = self.tab_pages[&self.active_tab].root.window_ids();
        for wid in wids {
            if let Some(win) = self.windows.get_mut(&wid) {
                win.diff_mode = false;
                win.scrollbind = false;
            }
        }
        self.diff_cache = None;
    }

    /// Jumps `count` diff hunks forward (`]c`) or backward (`[c`) in the active diff window.
    pub fn jump_diff_hunk(&mut self, forward: bool, count: usize) -> bool {
        self.refresh_diff_cache();
        let Some(ref cache) = self.diff_cache else {
            return false;
        };
        let is_old = if self.active_window == cache.left_win {
            true
        } else if self.active_window == cache.right_win {
            false
        } else {
            return false;
        };
        let hunks = &cache.hunks;
        if hunks.is_empty() {
            return false;
        }

        let (cur_row, _) = self.cursor_row_byte_col();
        let mut row = cur_row.0;
        let mut target_row = None;
        for _ in 0..count.max(1) {
            let found = if forward {
                next_hunk_for_side(hunks, row, is_old)
            } else {
                prev_hunk_for_side(hunks, row, is_old)
            };
            let Some(h) = found else {
                break;
            };
            let next_row = if is_old { h.old_start } else { h.new_start };
            row = next_row;
            target_row = Some(next_row);
        }

        let Some(dest_row) = target_row else {
            return false;
        };
        let rope = self.active_buffer().rope();
        let clamped_row = dest_row.min(rope.len_lines().saturating_sub(1));
        let char_idx = CharIdx(rope.line_to_char(clamped_row));
        self.set_cursor(char_idx);
        true
    }

    /// Computes window rectangles, dividers, and the content rectangle for the active tabpage.
    #[must_use]
    pub fn compute_tab_layout(
        &self,
        term_cols: u16,
        term_rows: u16,
    ) -> (Vec<WindowRect>, Vec<Divider>, Rect) {
        let cmdline_rows: u16 = if term_rows >= 2 { 1 } else { 0 };
        let tabline_rows: u16 = u16::from(self.tabline_shown(term_rows));
        let content_area = Rect {
            row: tabline_rows,
            col: 0,
            width: term_cols,
            height: term_rows.saturating_sub(tabline_rows + cmdline_rows),
        };
        let active_tab = &self.tab_pages[&self.active_tab];
        let (rects, dividers) = active_tab
            .root
            .compute_layout_for_active(content_area, active_tab.active_window);
        (rects, dividers, content_area)
    }

    /// Synchronizes viewports, [`DisplayMap`]s, cursor visibility, and `scrollbind` for all
    /// visible windows in the active tabpage.
    pub fn sync_visible_viewports(
        &mut self,
        term_cols: u16,
        term_rows: u16,
        gutter_fn: impl Fn(usize, &WindowOptions) -> u16,
    ) {
        let (rects, _, content_area) = self.compute_tab_layout(term_cols, term_rows);
        self.last_layout_area = content_area;
        let old_active_top = self.windows[&self.active_window].top_visual_row;

        for wr in rects {
            let Some(win) = self.windows.get_mut(&wr.window_id) else {
                continue;
            };
            let Some(buf) = self.buffers.get(&win.buffer_id) else {
                continue;
            };
            let gutter = gutter_fn(buf.len_lines(), &win.options);
            let text_cols = wr.rect.width.saturating_sub(gutter).max(1);
            let text_rows = if wr.rect.height >= 2 {
                wr.rect.height - 1
            } else {
                1
            };
            win.viewport = (text_cols, text_rows);
            rebuild_window_display_map(win, buf);
            ensure_cursor_visible_in_window(win, buf);
        }

        self.sync_scrollbind_from_active(old_active_top);
        self.refresh_diff_cache();
    }

    /// Returns immutable tabpage summaries in display order for tabline rendering and hit-testing.
    #[must_use]
    pub fn tab_snapshots(&self) -> Vec<TabSnapshot> {
        self.tab_order
            .iter()
            .map(|tid| {
                let tp = &self.tab_pages[tid];
                let dirty = tp.root.window_ids().into_iter().any(|wid| {
                    self.windows
                        .get(&wid)
                        .and_then(|w| self.buffers.get(&w.buffer_id))
                        .is_some_and(Buffer::is_dirty)
                });
                let label = tp.label.clone().unwrap_or_else(|| {
                    self.windows
                        .get(&tp.active_window)
                        .and_then(|w| self.buffers.get(&w.buffer_id))
                        .and_then(|b| b.path())
                        .map_or_else(|| "[No Name]".to_owned(), |p| self.tab_path_label(p))
                });
                TabSnapshot {
                    id: *tid,
                    label,
                    active: *tid == self.active_tab,
                    dirty,
                    window_count: tp.root.window_ids().len(),
                }
            })
            .collect()
    }

    /// Tab label for a file: relative to the working directory when inside it,
    /// directories shortened to one letter (`c/r/s/main.rs`).
    fn tab_path_label(&self, path: &std::path::Path) -> String {
        let shown = self
            .statusline
            .cwd
            .as_deref()
            .and_then(|cwd| path.strip_prefix(cwd).ok())
            .unwrap_or(path);
        shorten_dirs(&shown.to_string_lossy())
    }

    /// Returns the diff virtual filler-row counts before each buffer row for `window_id`,
    /// if `window_id` is part of the active tab's diff pair.
    #[must_use]
    pub fn window_diff_filler_before(
        &self,
        window_id: WindowId,
    ) -> Option<BTreeMap<BufferRow, u16>> {
        let dc = self.active_diff_cache()?;
        if window_id == dc.left_win {
            Some(dc.left_filler_before.clone())
        } else if window_id == dc.right_win {
            Some(dc.right_filler_before.clone())
        } else {
            None
        }
    }

    fn active_diff_cache(&self) -> Option<Arc<DiffPairCache>> {
        let (lw, rw) = self.active_diff_pair_ids()?;
        let lb = self.windows.get(&lw)?.buffer_id;
        let rb = self.windows.get(&rw)?.buffer_id;
        let lv = self.buffers.get(&lb)?.version();
        let rv = self.buffers.get(&rb)?.version();
        if let Some(ref c) = self.diff_cache
            && c.left_win == lw
            && c.left_buf == lb
            && c.left_ver == lv
            && c.right_win == rw
            && c.right_buf == rb
            && c.right_ver == rv
        {
            Some(Arc::clone(c))
        } else {
            self.compute_diff_pair(lw, rw)
        }
    }

    /// Produces an immutable [`RenderSnapshot`] of the active window, buffer, tabs, and splits.
    #[must_use]
    pub fn render_snapshot(
        &self,
        mode: &str,
        cmdline: Option<CmdlineSnapshot>,
        status_msg: Option<&str>,
    ) -> RenderSnapshot {
        let win = &self.windows[&self.active_window];
        let buf = &self.buffers[&win.buffer_id];
        let (buf_row, byte_col) = cursor_row_byte_col_for(win.cursor, buf);
        let vis_pt = win
            .display_map
            .buffer_to_visual(buf_row, byte_col, buf.rope());

        let tabs = self.tab_snapshots();

        let active_tab = &self.tab_pages[&self.active_tab];
        let (rects, dividers) = active_tab
            .root
            .compute_layout_for_active(self.last_layout_area, active_tab.active_window);

        let diff_cache = self.active_diff_cache();
        let diff_ref = diff_cache.as_deref();

        let windows = rects
            .into_iter()
            .filter_map(|wr| {
                let w = self.windows.get(&wr.window_id)?;
                let b = self.buffers.get(&w.buffer_id)?;
                let (w_row, w_col) = cursor_row_byte_col_for(w.cursor, b);
                let w_vis = w.display_map.buffer_to_visual(w_row, w_col, b.rope());
                let (diff_highlights, diff_inline, diff_filler_before, diff_filler_eof) =
                    if let Some(dc) = diff_ref {
                        if wr.window_id == dc.left_win {
                            (
                                dc.left_highlights.clone(),
                                dc.left_inline.clone(),
                                dc.left_filler_before.clone(),
                                dc.left_filler_eof,
                            )
                        } else if wr.window_id == dc.right_win {
                            (
                                dc.right_highlights.clone(),
                                dc.right_inline.clone(),
                                dc.right_filler_before.clone(),
                                dc.right_filler_eof,
                            )
                        } else {
                            (BTreeMap::new(), BTreeMap::new(), BTreeMap::new(), 0)
                        }
                    } else {
                        (BTreeMap::new(), BTreeMap::new(), BTreeMap::new(), 0)
                    };

                let is_active_win = wr.window_id == self.active_window;
                let (search_highlights, current_search_match) = if is_active_win {
                    (self.search_highlights.clone(), self.current_search_match)
                } else {
                    (BTreeMap::new(), None)
                };

                let yank_highlights = self
                    .yank_flash
                    .as_ref()
                    .filter(|f| f.buffer_id == w.buffer_id)
                    .map(|f| f.rows.clone())
                    .unwrap_or_default();
                let syntax_highlights = self.window_syntax_highlights(w, b, wr.rect.height);
                let fold_markers = self.window_fold_markers(w, b, wr.rect.height);
                let mark_signs = self.window_mark_signs(w, b, wr.rect.height);
                let indent_guides = self.window_indent_guides(w, b, wr.rect.height);
                let todo_comments =
                    self.window_todo_comments(w, b, wr.rect.height, &syntax_highlights);
                let diagnostics = self.window_diagnostics(w, b, wr.rect.height);
                let diagnostic_counts = if self.diagnostics.is_empty() {
                    [0; 4]
                } else {
                    crate::diagnostics::counts(&self.diagnostics.for_buffer(w.buffer_id, b))
                };

                Some(WindowRenderSnapshot {
                    window_id: wr.window_id,
                    buffer_id: w.buffer_id,
                    rect: wr.rect,
                    rope: b.rope().clone(),
                    version: b.version(),
                    display_map: Arc::clone(&w.display_map),
                    top_visual_row: w.top_visual_row,
                    left_col: w.left_col,
                    cursor: (w_row, w.cursor, w_vis),
                    options: w.options.clone(),
                    dirty: b.is_dirty(),
                    readonly: b.readonly(),
                    file_name: b.path().map(|p| p.display().to_string()),
                    active: is_active_win,
                    diff_highlights,
                    diff_inline,
                    diff_filler_before,
                    diff_filler_eof,
                    search_highlights,
                    current_search_match,
                    yank_highlights,
                    syntax_highlights,
                    fold_markers,
                    mark_signs,
                    indent_guides,
                    todo_comments,
                    diagnostics,
                    diagnostic_counts,
                    filetype: self.buffer_filetype(w.buffer_id, b),
                    line_ending: b.line_ending(),
                })
            })
            .collect();

        RenderSnapshot {
            rope: buf.rope().clone(),
            buffer_id: win.buffer_id,
            window_id: win.id,
            version: buf.version(),
            display_map: Arc::clone(&win.display_map),
            top_visual_row: win.top_visual_row,
            left_col: win.left_col,
            cursor: (buf_row, win.cursor, vis_pt),
            options: win.options.clone(),
            dirty: buf.is_dirty(),
            readonly: buf.readonly(),
            file_name: buf.path().map(|p| p.display().to_string()),
            cmdline,
            status_msg: status_msg.map(str::to_owned),
            floats: self.floats.clone(),
            cursor_float: self.cursor_float.as_ref().map(|f| f.float.clone()),
            mode: mode.to_owned(),
            tabs,
            windows,
            dividers,
            visual_selection: self.visual_selection.clone(),
            substitute_preview: self.substitute_preview.clone(),
            confirm_prompt: self.confirm_prompt.clone(),
            statusline: self.statusline.clone(),
            showtabline: self.showtabline,
        }
    }

    /// File type of the active buffer: its own, then the attached grammar,
    /// then a guess from the file name (the same value the statusline shows).
    #[must_use]
    pub fn active_filetype(&self) -> Option<String> {
        let id = self.active_buffer_id();
        self.buffer_filetype(id, self.active_buffer())
    }

    /// File type shown in the statusline: the buffer's own, then the attached
    /// grammar, then a guess from the file name.
    fn buffer_filetype(&self, id: BufferId, buf: &Buffer) -> Option<String> {
        if let Some(ft) = buf.filetype() {
            return Some(ft.to_owned());
        }
        #[cfg(feature = "treesitter")]
        if let Some(lang) = self.syntax_map.language(id) {
            return Some(lang.to_owned());
        }
        #[cfg(not(feature = "treesitter"))]
        let _ = id;
        buf.path()
            .and_then(|p| crate::statusline::guess_filetype(p))
    }

    /// Statusline settings projected into every [`RenderSnapshot`].
    #[must_use]
    pub const fn statusline_settings(&self) -> &crate::statusline::StatuslineSettings {
        &self.statusline
    }

    /// Replaces the statusline settings (style, icons, git branch).
    pub fn set_statusline_settings(&mut self, settings: crate::statusline::StatuslineSettings) {
        self.statusline = settings;
    }

    /// Sets the tabline policy (`showtabline`: `0` never, `1` with 2+ tabs, `2` always).
    pub const fn set_showtabline(&mut self, value: u8) {
        self.showtabline = value;
    }

    /// Sets where new windows open (`[windows]` in `config.toml`).
    pub const fn set_window_placement(&mut self, placement: WindowPlacement) {
        self.window_placement = placement;
    }

    /// Where new windows open.
    #[must_use]
    pub const fn window_placement(&self) -> WindowPlacement {
        self.window_placement
    }

    /// Whether the tabline row is shown on a terminal `term_rows` tall.
    #[must_use]
    pub fn tabline_shown(&self, term_rows: u16) -> bool {
        tabline_visible(self.showtabline, self.tab_order.len(), term_rows)
    }

    /// Updates only the git branch shown in the statusline.
    pub fn set_git_head(&mut self, head: Option<String>) {
        self.statusline.git_head = head;
    }

    fn insert_and_focus_buffer(&mut self, buf: Buffer) -> BufferId {
        let can_replace_initial_scratch = self.buffers.len() == 1 && {
            let only_id = *self.buffers.keys().next().unwrap();
            let only = &self.buffers[&only_id];
            only.path().is_none()
                && !only.is_dirty()
                && only.len_bytes() == 0
                && only.version() == BufferVersion(0)
        };

        let old_scratch_id = if can_replace_initial_scratch {
            Some(*self.buffers.keys().next().unwrap())
        } else {
            None
        };

        let new_id = BufferId(self.next_buffer_id);
        self.next_buffer_id = self.next_buffer_id.saturating_add(1);
        self.buffers.insert(new_id, buf);
        self.focus_buffer_in_active_window(new_id);

        if let Some(old_id) = old_scratch_id {
            let referenced_elsewhere = self.windows.values().any(|w| w.buffer_id == old_id);
            if !referenced_elsewhere {
                self.buffers.remove(&old_id);
                for win in self.windows.values_mut() {
                    if win.alternate_buffer == Some(old_id) {
                        win.alternate_buffer = None;
                    }
                }
            }
        }

        new_id
    }

    fn focus_buffer_in_active_window(&mut self, buffer_id: BufferId) {
        let old_top = self.windows[&self.active_window].top_visual_row;
        let win = self.windows.get_mut(&self.active_window).unwrap();
        let buf = &self.buffers[&buffer_id];
        if win.buffer_id != buffer_id {
            if self.buffers.contains_key(&win.buffer_id) {
                win.alternate_buffer = Some(win.buffer_id);
            }
            win.buffer_id = buffer_id;
            win.cursor = CharIdx(0);
            win.top_visual_row = VisualRow(0);
            win.left_col = DisplayCol(0);
        } else {
            win.cursor = CharIdx(win.cursor.0.min(buf.len_chars()));
        }
        rebuild_window_display_map(win, buf);
        ensure_cursor_visible_in_window(win, buf);
        self.sync_scrollbind_from_active(old_top);
        self.refresh_diff_cache();
    }

    fn sync_windows_for_buffer(&mut self, buffer_id: BufferId) {
        let Some(buf) = self.buffers.get(&buffer_id) else {
            return;
        };
        let max_char = buf.len_chars();
        for win in self.windows.values_mut() {
            if win.buffer_id == buffer_id {
                win.cursor = CharIdx(win.cursor.0.min(max_char));
                rebuild_window_display_map(win, buf);
                ensure_cursor_visible_in_window(win, buf);
            }
        }
    }

    fn sync_tabs_cache_for(&mut self, tab_id: TabId) {
        if let Some(tp) = self.tab_pages.get(&tab_id) {
            self.tabs.insert(tab_id, tp.root.window_ids());
        }
    }

    fn active_diff_pair_ids(&self) -> Option<(WindowId, WindowId)> {
        let tab = self.tab_pages.get(&self.active_tab)?;
        let diff_wins: Vec<WindowId> = tab
            .root
            .window_ids()
            .into_iter()
            .filter(|wid| self.windows.get(wid).is_some_and(|w| w.diff_mode))
            .collect();
        if diff_wins.len() <= 1 {
            return None;
        }
        if diff_wins.len() == 2 {
            return Some((diff_wins[0], diff_wins[1]));
        }
        if let Some(active_pos) = diff_wins.iter().position(|&id| id == self.active_window) {
            let other_pos = if active_pos == 0 { 1 } else { 0 };
            if active_pos < other_pos {
                Some((diff_wins[active_pos], diff_wins[other_pos]))
            } else {
                Some((diff_wins[other_pos], diff_wins[active_pos]))
            }
        } else {
            Some((diff_wins[0], diff_wins[1]))
        }
    }

    fn refresh_diff_cache(&mut self) {
        let Some((lw, rw)) = self.active_diff_pair_ids() else {
            self.diff_cache = None;
            return;
        };
        let lb = self.windows[&lw].buffer_id;
        let rb = self.windows[&rw].buffer_id;
        let lv = self.buffers[&lb].version();
        let rv = self.buffers[&rb].version();

        if let Some(ref c) = self.diff_cache
            && c.left_win == lw
            && c.left_buf == lb
            && c.left_ver == lv
            && c.right_win == rw
            && c.right_buf == rb
            && c.right_ver == rv
        {
            return;
        }
        self.diff_cache = self.compute_diff_pair(lw, rw);
    }

    fn compute_diff_pair(
        &self,
        left_win: WindowId,
        right_win: WindowId,
    ) -> Option<Arc<DiffPairCache>> {
        let lw = self.windows.get(&left_win)?;
        let rw = self.windows.get(&right_win)?;
        let lb = self.buffers.get(&lw.buffer_id)?;
        let rb = self.buffers.get(&rw.buffer_id)?;

        let old_text = lb.rope().to_string();
        let new_text = rb.rope().to_string();
        let old_lines = diff_line_count(&old_text);
        let new_lines = diff_line_count(&new_text);
        let hunks = compute_hunks(&old_text, &new_text);
        let aligned_rows = align_diff_rows(old_lines, new_lines, &hunks);

        let mut left_highlights = BTreeMap::new();
        let mut right_highlights = BTreeMap::new();
        let mut left_inline = BTreeMap::new();
        let mut right_inline = BTreeMap::new();
        let mut left_filler_before = BTreeMap::new();
        let mut right_filler_before = BTreeMap::new();
        let mut pending_left_filler: u16 = 0;
        let mut pending_right_filler: u16 = 0;

        for ar in &aligned_rows {
            match (ar.left_row, ar.right_row, ar.kind) {
                (Some(lr), Some(rr), DiffRowKind::Equal) => {
                    if pending_left_filler > 0 {
                        left_filler_before.insert(lr, pending_left_filler);
                        pending_left_filler = 0;
                    }
                    if pending_right_filler > 0 {
                        right_filler_before.insert(rr, pending_right_filler);
                        pending_right_filler = 0;
                    }
                }
                (Some(lr), Some(rr), DiffRowKind::Modified) => {
                    if pending_left_filler > 0 {
                        left_filler_before.insert(lr, pending_left_filler);
                        pending_left_filler = 0;
                    }
                    if pending_right_filler > 0 {
                        right_filler_before.insert(rr, pending_right_filler);
                        pending_right_filler = 0;
                    }
                    left_highlights.insert(lr, DiffRowKind::Modified);
                    right_highlights.insert(rr, DiffRowKind::Modified);
                    let old_line = lb.line(lr).map(|s| s.to_string()).unwrap_or_default();
                    let new_line = rb.line(rr).map(|s| s.to_string()).unwrap_or_default();
                    let (old_ranges, new_ranges) = diff_inline_bytes(
                        old_line.trim_end_matches(['\n', '\r']),
                        new_line.trim_end_matches(['\n', '\r']),
                    );
                    if !old_ranges.is_empty() {
                        left_inline.insert(lr, old_ranges);
                    }
                    if !new_ranges.is_empty() {
                        right_inline.insert(rr, new_ranges);
                    }
                }
                (Some(lr), None, DiffRowKind::Deleted) => {
                    if pending_left_filler > 0 {
                        left_filler_before.insert(lr, pending_left_filler);
                        pending_left_filler = 0;
                    }
                    left_highlights.insert(lr, DiffRowKind::Deleted);
                    pending_right_filler = pending_right_filler.saturating_add(1);
                }
                (None, Some(rr), DiffRowKind::Added) => {
                    if pending_right_filler > 0 {
                        right_filler_before.insert(rr, pending_right_filler);
                        pending_right_filler = 0;
                    }
                    right_highlights.insert(rr, DiffRowKind::Added);
                    pending_left_filler = pending_left_filler.saturating_add(1);
                }
                _ => {}
            }
        }

        Some(Arc::new(DiffPairCache {
            left_win,
            left_buf: lw.buffer_id,
            left_ver: lb.version(),
            right_win,
            right_buf: rw.buffer_id,
            right_ver: rb.version(),
            hunks,
            aligned_rows,
            left_highlights,
            right_highlights,
            left_inline,
            right_inline,
            left_filler_before,
            right_filler_before,
            left_filler_eof: pending_left_filler,
            right_filler_eof: pending_right_filler,
        }))
    }

    fn sync_scrollbind_from_active(&mut self, old_top: VisualRow) {
        self.sync_scrollbind_from_window(self.active_window, old_top);
    }

    fn sync_scrollbind_from_window(&mut self, source_id: WindowId, old_top: VisualRow) {
        let Some(source_win) = self.windows.get(&source_id) else {
            return;
        };
        if !source_win.scrollbind {
            return;
        }
        let new_top = source_win.top_visual_row;
        if new_top == old_top {
            return;
        }
        let delta = new_top.0 as isize - old_top.0 as isize;
        let source_diff_mode = source_win.diff_mode;
        let source_buf_id = source_win.buffer_id;
        let source_dm = Arc::clone(&source_win.display_map);

        let sibling_ids: Vec<WindowId> = self.tab_pages[&self.active_tab]
            .root
            .window_ids()
            .into_iter()
            .filter(|&wid| wid != source_id && self.windows.get(&wid).is_some_and(|w| w.scrollbind))
            .collect();
        if sibling_ids.is_empty() {
            return;
        }

        if source_diff_mode {
            self.refresh_diff_cache();
        }

        let diff_cache = self.diff_cache.clone();

        let Some(source_buf) = self.buffers.get(&source_buf_id) else {
            return;
        };
        let source_rope = source_buf.rope().clone();
        let source_bp = source_dm.visual_to_buffer(new_top, DisplayCol(0), &source_rope);
        let source_row_start_vrow = source_dm
            .buffer_to_visual(source_bp.row, 0, &source_rope)
            .row
            .0;
        let sub_wrap = new_top.0.saturating_sub(source_row_start_vrow);

        for sib_id in sibling_ids {
            let Some(sib_buf_id) = self.windows.get(&sib_id).map(|w| w.buffer_id) else {
                continue;
            };
            let Some(sib_buf) = self.buffers.get(&sib_buf_id) else {
                continue;
            };

            let target_top = if source_diff_mode
                && self.windows[&sib_id].diff_mode
                && let Some(ref dc) = diff_cache
                && ((source_id == dc.left_win && sib_id == dc.right_win)
                    || (source_id == dc.right_win && sib_id == dc.left_win))
            {
                let source_is_left = source_id == dc.left_win;
                let sib_row = map_diff_row(&dc.aligned_rows, source_bp.row, source_is_left)
                    .unwrap_or(source_bp.row)
                    .min(BufferRow(sib_buf.len_lines().saturating_sub(1)));
                let sib_win = self.windows.get_mut(&sib_id).unwrap();
                rebuild_window_display_map(sib_win, sib_buf);
                let sib_vrow = sib_win
                    .display_map
                    .buffer_to_visual(sib_row, 0, sib_buf.rope())
                    .row
                    .0
                    + sub_wrap;
                let max_vrow = sib_win.display_map.visual_line_count().saturating_sub(1);
                VisualRow(sib_vrow.min(max_vrow))
            } else {
                let sib_win = self.windows.get_mut(&sib_id).unwrap();
                rebuild_window_display_map(sib_win, sib_buf);
                let max_vrow = sib_win.display_map.visual_line_count().saturating_sub(1);
                let shifted = (sib_win.top_visual_row.0 as isize + delta)
                    .clamp(0, max_vrow as isize) as usize;
                VisualRow(shifted)
            };

            if let Some(sib_win) = self.windows.get_mut(&sib_id) {
                sib_win.top_visual_row = target_top;
            }
        }
    }
}

fn map_diff_row(
    aligned: &[AlignedDiffRow],
    source_row: BufferRow,
    source_is_left: bool,
) -> Option<BufferRow> {
    let idx = aligned.iter().position(|r| {
        if source_is_left {
            r.left_row == Some(source_row)
        } else {
            r.right_row == Some(source_row)
        }
    })?;
    let get_sib = |r: &AlignedDiffRow| {
        if source_is_left {
            r.right_row
        } else {
            r.left_row
        }
    };
    if let Some(exact) = get_sib(&aligned[idx]) {
        return Some(exact);
    }
    if let Some(forward) = aligned[idx + 1..].iter().find_map(get_sib) {
        return Some(forward);
    }
    aligned[..idx].iter().rev().find_map(get_sib)
}

fn format_quickfix_buffer(entries: &[QuickfixEntry]) -> Buffer {
    let mut text = String::new();
    for (idx, e) in entries.iter().enumerate() {
        if idx > 0 {
            text.push('\n');
        }
        let path = if e.path.as_os_str().is_empty() {
            "[No Name]".to_owned()
        } else {
            e.path.display().to_string()
        };
        let _ = write!(text, "{path}:{}:{}: {}", e.row.0 + 1, e.col + 1, e.text);
    }
    let mut buf = Buffer::from_text(&text);
    buf.set_readonly(true);
    buf.set_filetype(Some(CompactString::const_new("qf")));
    buf.mark_saved();
    buf
}

fn cursor_row_byte_col_for(cursor: CharIdx, buf: &Buffer) -> (BufferRow, usize) {
    let rope = buf.rope();
    let clamped_char = cursor.0.min(rope.len_chars());
    let row = rope.char_to_line(clamped_char);
    let line_start_byte = rope.line_to_byte(row);
    let cursor_byte = rope.char_to_byte(clamped_char);
    (BufferRow(row), cursor_byte.saturating_sub(line_start_byte))
}

/// Buffer rows `win` shows on a screen of `height` rows (closed folds count
/// as all their rows).
/// Text of `row` without its line ending.
fn line_text(rope: &ropey::Rope, row: usize) -> String {
    let mut text: String = rope.line(row).chars().collect();
    while text.ends_with('\n') || text.ends_with('\r') {
        text.pop();
    }
    text
}

fn visible_buffer_rows(win: &WindowState, height: u16) -> std::ops::Range<usize> {
    let dm = &win.display_map;
    let first = dm
        .visual_row(win.top_visual_row)
        .map_or(0, |e| e.buffer_row.0);
    let last_vrow = VisualRow(win.top_visual_row.0 + usize::from(height));
    let last = (win.top_visual_row.0..=last_vrow.0)
        .rev()
        .find_map(|v| dm.visual_row(VisualRow(v)))
        .map_or(first, |e| e.fold_end.unwrap_or(e.buffer_row).0);
    first..last + 2
}

/// `win`'s closed folds, or none while they lag behind an edit of `buf`.
fn live_closed_folds<'a>(win: &'a WindowState, buf: &Buffer) -> &'a [(usize, usize)] {
    if win.folds_buffer_version == buf.version() {
        &win.closed_folds
    } else {
        &[]
    }
}

/// The operator behind a [`YankEvent`] (Vim's `v:event.operator`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum YankOperator {
    /// `y` and other yanks.
    Yank,
    /// `d`, `c`, `x` and other deletes that fill a register.
    Delete,
}

/// Text written to a register by a yank or delete (Vim's `TextYankPost`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct YankEvent {
    /// Yank or delete.
    pub operator: YankOperator,
    /// Register named by the user (`"a`), or `None` for the default.
    pub register: Option<RegisterName>,
    /// The text and its kind.
    pub entry: RegisterEntry,
}

/// The outermost fold in `closed` containing `row`.
fn outermost_closed_fold(closed: &[(usize, usize)], row: usize) -> Option<(usize, usize)> {
    closed
        .iter()
        .filter(|&&(s, e)| s <= row && row <= e)
        .max_by_key(|&&(s, e)| (std::cmp::Reverse(s), e))
        .copied()
}

/// Moves closed folds to follow buffer edits: folds below an edit shift by
/// the lines it added or removed, folds around it grow or shrink, and folds
/// the edit cuts across (or a wholesale reset) are dropped.
#[cfg(feature = "treesitter")]
fn shift_closed_folds(
    closed: &mut Vec<(usize, usize)>,
    edits: &crate::buffer::SyntaxEdits,
    line_count: usize,
) {
    let crate::buffer::SyntaxEdits::Incremental(edits) = edits else {
        closed.clear();
        return;
    };
    for edit in edits {
        let first = edit.start_position.row;
        let old_last = edit.old_end_position.row;
        let new_last = edit.new_end_position.row;
        // An edit ending at column 0 of a row leaves that row's text alone.
        let ends_before =
            |row: usize| old_last < row || (old_last == row && edit.old_end_position.column == 0);
        let shift = |row: usize| (row + new_last).checked_sub(old_last);
        closed.retain_mut(|(s, e)| {
            if ends_before(*s) {
                // Entirely above the fold.
                match (shift(*s), shift(*e)) {
                    (Some(ns), Some(ne)) => {
                        (*s, *e) = (ns, ne);
                        true
                    }
                    _ => false,
                }
            } else if first > *e {
                true
            } else if first >= *s && old_last <= *e {
                // Inside the fold.
                match shift(*e) {
                    Some(ne) if ne > *s => {
                        *e = ne;
                        true
                    }
                    _ => false,
                }
            } else {
                false
            }
        });
    }
    closed.retain(|&(s, e)| s < e && e < line_count);
    closed.sort_unstable();
    closed.dedup();
}

/// The closed fold line for rows `start..=end` (see [`crate::foldtext`]).
fn fold_text(buf: &Buffer, start: usize, end: usize) -> crate::foldtext::FoldText {
    let line = |row: usize| {
        buf.rope()
            .get_line(row)
            .map(|l| l.to_string())
            .unwrap_or_default()
    };
    crate::foldtext::FoldText::new(&line(start), &line(end))
}

fn rebuild_window_display_map(win: &mut WindowState, buf: &Buffer) {
    if win.cached_buffer_id != win.buffer_id && !win.closed_folds.is_empty() {
        // Folds belong to the buffer the window showed before.
        win.closed_folds.clear();
        win.fold_version += 1;
    }
    let params = (
        win.viewport.0,
        win.options.wrap,
        win.options.breakindent,
        win.options.tabstop,
        win.fold_version,
    );
    if win.cached_buffer_id == win.buffer_id
        && win.cached_version == buf.version()
        && win.cached_params == params
    {
        return;
    }

    let folds = live_closed_folds(win, buf)
        .iter()
        .map(|&(start, end)| crate::display_map::FoldRegion {
            start_row: BufferRow(start),
            end_row: BufferRow(end),
            text: fold_text(buf, start, end),
        })
        .collect();
    // The render snapshot drops its `Arc` clone at the end of each frame, so the
    // map is normally unique here and is updated in place. Cloning only happens
    // while a snapshot is still alive, which keeps that snapshot unchanged.
    let dm = Arc::make_mut(&mut win.display_map);
    dm.set_folds(folds);
    dm.rebuild(
        buf.rope(),
        win.viewport.0,
        win.options.wrap,
        win.options.breakindent,
        win.options.tabstop,
    );
    win.cached_buffer_id = win.buffer_id;
    win.cached_version = buf.version();
    win.cached_params = params;
}

fn ensure_cursor_visible_in_window(win: &mut WindowState, buf: &Buffer) {
    let (buf_row, byte_col) = cursor_row_byte_col_for(win.cursor, buf);
    let vis = win
        .display_map
        .buffer_to_visual(buf_row, byte_col, buf.rope());

    let total_vrows = win.display_map.visual_line_count().max(1);
    let view_rows = usize::from(win.viewport.1).max(1);
    let scrolloff = usize::from(win.options.scrolloff).min(view_rows.saturating_sub(1) / 2);

    let mut top = win.top_visual_row.0.min(total_vrows.saturating_sub(1));
    if vis.row.0 < top + scrolloff {
        top = vis.row.0.saturating_sub(scrolloff);
    } else if vis.row.0 >= top + view_rows - scrolloff {
        top = (vis.row.0 + scrolloff + 1).saturating_sub(view_rows);
    }
    win.top_visual_row = VisualRow(top.min(total_vrows.saturating_sub(1)));

    if win.options.wrap {
        win.left_col = DisplayCol(0);
    } else {
        let view_cols = usize::from(win.viewport.0).max(1);
        let mut left = win.left_col.0;
        if vis.col.0 < left {
            left = vis.col.0;
        } else if vis.col.0 >= left + view_cols {
            left = vis.col.0 + 1 - view_cols;
        }
        win.left_col = DisplayCol(left);
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use tempfile::tempdir;

    use super::*;
    use crate::coords::ByteIdx;
    use crate::tx::{ChangeSet, Edit, TxOrigin};

    #[test]
    fn default_window_options_match_rue_config() {
        let opts = WindowOptions::default();
        assert!(opts.number);
        assert!(!opts.relativenumber);
        assert!(opts.wrap);
        assert!(opts.breakindent);
        assert_eq!(opts.tabstop, 8);
        assert!(opts.list);
        assert_eq!(opts.listchars.tab, "» ");
        assert_eq!(opts.listchars.trail, '·');
        assert_eq!(opts.listchars.nbsp, '␣');
        assert!(opts.cursorline);
        assert!(opts.signcolumn);
        assert_eq!(opts.scrolloff, 10);
    }

    #[test]
    fn memory_clipboard_roundtrip() {
        let mut editor = EditorState::new();
        editor.clipboard_mut().set_text("hello rust").unwrap();
        assert_eq!(editor.clipboard_mut().get_text().unwrap(), "hello rust");
    }

    #[cfg(unix)]
    #[test]
    fn open_file_deduplicates_symlinks_by_dev_and_ino() {
        use std::os::unix::fs::symlink;

        let dir = tempdir().unwrap();
        let target = dir.path().join("main.rs");
        fs::write(&target, "fn main() {}\n").unwrap();
        let link = dir.path().join("alias.rs");
        symlink(&target, &link).unwrap();

        let mut editor = EditorState::new();
        let id1 = editor.open_file(&target).unwrap();
        let id2 = editor.open_file(&link).unwrap();
        assert_eq!(id1, id2);
        assert_eq!(editor.buffer_ids().count(), 1);
    }

    #[test]
    fn tab_labels_shorten_dirs_and_count_windows() {
        assert_eq!(shorten_dirs("crates/ruvi/src/main.rs"), "c/r/s/main.rs");
        assert_eq!(
            shorten_dirs("/home/.config/nvim/init.lua"),
            "/h/.c/n/init.lua"
        );
        assert_eq!(shorten_dirs("main.rs"), "main.rs");

        assert!(!tabline_visible(1, 1, 24));
        assert!(tabline_visible(1, 2, 24));
        assert!(tabline_visible(2, 1, 24));
        assert!(!tabline_visible(0, 3, 24));
        assert!(!tabline_visible(2, 3, 2));

        let mut ed = EditorState::new();
        let mut settings = ed.statusline_settings().clone();
        settings.cwd = Some(PathBuf::from("/work/ruvi"));
        ed.set_statusline_settings(settings);
        ed.open_text("x", Some(PathBuf::from("/work/ruvi/crates/core/lib.rs")));
        ed.split_active(SplitAxis::Vertical, true);
        let tabs = ed.tab_snapshots();
        assert_eq!(tabs[0].label, "c/c/lib.rs");
        assert_eq!(tabs[0].window_count, 2);

        assert!(!ed.tabline_shown(24));
        ed.set_showtabline(2);
        assert!(ed.tabline_shown(24));
        let (_, _, area) = ed.compute_tab_layout(80, 24);
        assert_eq!(area.row, 1);
    }

    #[test]
    fn yank_flash_shows_byte_ranges_until_its_deadline() {
        let mut editor = EditorState::new();
        editor.open_text("héllo\nworld\n", None);
        editor.set_viewport(40, 10);
        // Off by default.
        editor.flash_yank_chars(CharIdx(0), CharIdx(3));
        assert!(editor.yank_flash_deadline().is_none());

        editor.set_yank_highlight(Some(std::time::Duration::from_millis(150)));
        editor.flash_yank_chars(CharIdx(1), CharIdx(9));
        let snap = editor.render_snapshot("NORMAL", None, None);
        let win = &snap.windows[0];
        assert_eq!(win.yank_highlights.get(&BufferRow(0)), Some(&vec![(1, 7)]));
        assert_eq!(win.yank_highlights.get(&BufferRow(1)), Some(&vec![(0, 3)]));

        let deadline = editor.yank_flash_deadline().expect("flash");
        assert!(!editor.expire_yank_flash(deadline - std::time::Duration::from_millis(1)));
        assert!(editor.expire_yank_flash(deadline));
        let snap = editor.render_snapshot("NORMAL", None, None);
        assert!(snap.windows[0].yank_highlights.is_empty());
    }

    #[test]
    fn render_snapshot_and_scrolloff_update() {
        let mut editor = EditorState::new();
        let lines: String = (0..50).map(|i| format!("line {i}\n")).collect();
        editor.open_text(&lines, None);
        editor.set_viewport(40, 20);

        let snap0 = editor.render_snapshot("NORMAL", None, None);
        assert_eq!(snap0.mode, "NORMAL");
        assert_eq!(snap0.top_visual_row, VisualRow(0));
        assert!(!snap0.dirty);

        // Move cursor to line 30 (char index near line 30)
        let target_char = CharIdx(editor.active_buffer().rope().line_to_char(30));
        editor.set_cursor(target_char);
        let snap1 = editor.render_snapshot("NORMAL", None, Some("moved"));
        assert_eq!(snap1.cursor.0, BufferRow(30));
        assert_eq!(snap1.status_msg.as_deref(), Some("moved"));
        // With viewport height 20 and scrolloff 10 (clamped to 9), cursor row 30 keeps top around 20
        assert!(snap1.top_visual_row.0 > 0);
        assert!(snap1.top_visual_row.0 <= 30);

        // Edit and verify snapshot captures updated version & dirty flag
        let tx = Transaction::new(
            ChangeSet::single(
                Edit::new(ByteIdx(0), ByteIdx(0), "// "),
                editor.active_buffer().rope(),
            )
            .unwrap(),
            Some(target_char),
            Some(CharIdx(3)),
            None,
            TxOrigin::User,
        );
        editor.commit_active(tx).unwrap();
        let snap2 = editor.render_snapshot("INSERT", None, None);
        assert!(snap2.dirty);
        assert_eq!(snap2.version, BufferVersion(1));
    }

    #[test]
    fn display_map_is_updated_in_place_unless_a_snapshot_holds_it() {
        fn insert_line_at_start(editor: &mut EditorState) {
            let tx = Transaction::new(
                ChangeSet::single(
                    Edit::new(ByteIdx(0), ByteIdx(0), "new\n"),
                    editor.active_buffer().rope(),
                )
                .unwrap(),
                Some(CharIdx(0)),
                Some(CharIdx(0)),
                None,
                TxOrigin::User,
            );
            editor.commit_active(tx).unwrap();
        }

        let mut editor = EditorState::new();
        editor.open_text("alpha\nbeta\n", None);
        editor.set_viewport(40, 10);
        let rows = |editor: &EditorState| editor.active_window().display_map.visual_line_count();

        // No snapshot alive: the map is reused, not copied.
        let before = Arc::as_ptr(&editor.active_window().display_map);
        let rows_before = rows(&editor);
        insert_line_at_start(&mut editor);
        assert_eq!(Arc::as_ptr(&editor.active_window().display_map), before);
        assert_eq!(rows(&editor), rows_before + 1);

        // A live snapshot keeps the map it was taken with.
        let snap = editor.render_snapshot("NORMAL", None, None);
        let held_rows = snap.display_map.visual_line_count();
        insert_line_at_start(&mut editor);
        assert_ne!(
            Arc::as_ptr(&editor.active_window().display_map),
            Arc::as_ptr(&snap.display_map)
        );
        assert_eq!(snap.display_map.visual_line_count(), held_rows);
        assert_eq!(rows(&editor), held_rows + 1);
    }
}
