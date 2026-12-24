//! Editor state management, window options, clipboard abstraction, and immutable render snapshots.

mod buffers;
mod decorations;
pub mod diagnostics;
mod diff;
mod folds;
mod marks;
mod message_area;
mod quickfix;
mod registers;
mod scratch;
mod snapshot;
mod substitute_preview;
mod tab_close;
mod viewport;
mod virtual_lines;
mod windows;

pub use self::scratch::SearchRows;
pub use self::substitute_preview::{
    SubstitutePreviewRow, SubstitutePreviewSnapshot, SubstituteReplacementSpan,
    project_syntax_spans,
};

use self::diff::map_diff_row;
#[cfg(feature = "treesitter")]
use self::folds::shift_closed_folds;
use self::folds::{fold_text, live_closed_folds, outermost_closed_fold};
pub use self::tab_close::{
    TAB_CLOSE_DEFAULT_PADDING, TAB_CLOSE_ICON_NERD, TAB_CLOSE_ICON_PLAIN, TabClose, TabCloseButton,
};
use self::viewport::ensure_cursor_visible_in_window;
pub use self::virtual_lines::{VirtualLine, VirtualLineKind, WindowVirtualLines};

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
    /// The widest a paragraph gets, in cells (`80`): caps the explanation
    /// boxes of the map tab (decision 0031).
    pub textwidth: u16,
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
            textwidth: 80,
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
    /// The line drawn as selected (the completion menu's choice).
    pub selected: Option<usize>,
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
    /// `true` if the mouse is over this tab.
    pub hovered: bool,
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
    /// Whether the buffer stands for a view ruvi draws (only its name shows).
    pub view: bool,
    /// Whether this window is the currently focused window.
    pub active: bool,
    /// Per-row diff classification when paired in diff mode or with virtual lines.
    pub diff_highlights: BTreeMap<BufferRow, DiffRowKind>,
    /// Virtual lines drawn before each visible buffer row.
    pub virtual_lines: BTreeMap<BufferRow, Vec<VirtualLine>>,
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
    /// Whether the active buffer stands for a view ruvi draws.
    pub view: bool,
    /// Active command line overlay, if in Command mode.
    pub cmdline: Option<CmdlineSnapshot>,
    /// Optional status/error message.
    pub status_msg: Option<String>,
    /// First row of `status_msg` on the more prompt's page.
    pub status_msg_top: usize,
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
    /// Work progress window in the bottom-right corner, if any work runs.
    pub progress: Option<crate::overlays::ProgressSnapshot>,
    /// Centered dialog waiting for an answer, if any.
    pub dialog: Option<crate::overlays::DialogSnapshot>,
    /// Statusline style and data set by the host.
    pub statusline: crate::statusline::StatuslineSettings,
    /// Tabline policy (`showtabline`: `0` never, `1` with 2+ tabs, `2` always).
    pub showtabline: u8,
    /// Rows kept free under the windows for a docked box.
    pub dock_rows: u16,
    /// Close button after each tab's label.
    pub tab_close: TabClose,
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
    /// Rows drawn between the buffer's lines (a review's deleted text).
    virtual_lines: Option<Arc<WindowVirtualLines>>,
    /// A filetype whose keys this window uses on top of its buffer's.
    key_layer: Option<CompactString>,
    /// Set by [`EditorState::hide_window_gutter`]: the next buffer brings it back.
    gutter_hidden: bool,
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
            virtual_lines: None,
            key_layer: None,
            gutter_hidden: false,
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
    cursor_float: Option<diagnostics::CursorFloatState>,
    /// The completion menu; unlike `cursor_float` it stays while typing.
    completion_menu: Option<CursorFloatSnapshot>,
    floats: Vec<FloatSnapshot>,
    visual_selection: Option<VisualSelectionSnapshot>,
    search_highlights: BTreeMap<BufferRow, Vec<(usize, usize)>>,
    current_search_match: Option<(BufferRow, usize, usize)>,
    yank_flash: Option<YankFlash>,
    yank_flash_duration: Option<std::time::Duration>,
    substitute_preview: Option<SubstitutePreviewSnapshot>,
    confirm_prompt: Option<String>,
    message_pager: crate::message_pager::MessagePager,
    progress: Option<crate::overlays::ProgressSnapshot>,
    dialog: Option<crate::overlays::DialogSnapshot>,
    last_layout_area: Rect,
    unsaved: scratch::Unsaved,
    dock_rows: BTreeMap<TabId, u16>,
    diff_cache: Option<Arc<DiffPairCache>>,
    default_options: WindowOptions,
    #[cfg(feature = "treesitter")]
    syntax_map: crate::syntax_map::SyntaxMap,
    syntax_pending: bool,
    statusline: crate::statusline::StatuslineSettings,
    showtabline: u8,
    tab_close: TabClose,
    hovered_tab: Option<TabId>,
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
            completion_menu: None,
            floats: Vec::new(),
            visual_selection: None,
            search_highlights: BTreeMap::new(),
            current_search_match: None,
            yank_flash: None,
            yank_flash_duration: None,
            substitute_preview: None,
            confirm_prompt: None,
            message_pager: crate::message_pager::MessagePager::default(),
            progress: None,
            dialog: None,
            last_layout_area: Rect {
                row: 0,
                col: 0,
                width: 80,
                height: 24,
            },
            unsaved: scratch::Unsaved::default(),
            dock_rows: BTreeMap::new(),
            diff_cache: None,
            default_options: options,
            #[cfg(feature = "treesitter")]
            syntax_map: crate::syntax_map::SyntaxMap::default(),
            syntax_pending: false,
            statusline: crate::statusline::StatuslineSettings::default(),
            showtabline: 1,
            tab_close: TabClose::hidden(),
            hovered_tab: None,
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
    #[cfg_attr(
        not(feature = "treesitter"),
        expect(clippy::missing_const_for_fn, unused_variables, reason = "stub")
    )]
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

    /// `true` when the last [`EditorState::sync_syntax`] left a parse unfinished.
    #[must_use]
    pub const fn syntax_pending(&self) -> bool {
        self.syntax_pending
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

    /// Sets or clears the work progress window (bottom-right corner).
    pub fn set_progress(&mut self, progress: Option<crate::overlays::ProgressSnapshot>) {
        self.progress = progress;
    }

    /// Sets or clears the centered dialog.
    pub fn set_dialog(&mut self, dialog: Option<crate::overlays::DialogSnapshot>) {
        self.dialog = dialog;
    }

    /// The centered dialog on the screen, if any.
    #[must_use]
    pub const fn dialog(&self) -> Option<&crate::overlays::DialogSnapshot> {
        self.dialog.as_ref()
    }

    /// The centered dialog, to move its selection.
    pub const fn dialog_mut(&mut self) -> Option<&mut crate::overlays::DialogSnapshot> {
        self.dialog.as_mut()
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

    /// File type of the active buffer: its own, then the attached grammar,
    /// then a guess from the file name (the same value the statusline shows).
    #[must_use]
    pub fn active_filetype(&self) -> Option<String> {
        let id = self.active_buffer_id();
        self.buffer_filetype(id, self.active_buffer())
    }

    /// File type shown in the statusline: the buffer's own, then the attached
    /// grammar, then a guess from the file name.
    #[cfg_attr(
        not(feature = "treesitter"),
        expect(clippy::unused_self, reason = "uses `self` with tree-sitter")
    )]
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
        assert!(
            !editor.expire_yank_flash(
                deadline
                    .checked_sub(std::time::Duration::from_millis(1))
                    .unwrap()
            )
        );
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
