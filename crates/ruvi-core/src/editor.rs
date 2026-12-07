//! Editor state management, window options, clipboard abstraction, and immutable render snapshots.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use compact_str::CompactString;
use thiserror::Error;

use crate::buffer::{Buffer, UndoOutcome};
use crate::coords::{BufferRow, CharIdx, DisplayCol, VisualPoint, VisualRow};
use crate::display_map::DisplayMap;
use crate::io::{self, IoError};
use crate::tx::{BufferVersion, InputEdit, Transaction, TxError};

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
    /// Current modal mode label (e.g., `"NORMAL"`, `"INSERT"`, `"COMMAND"`).
    pub mode: String,
}

/// Per-window state including cursor, scroll offset, options, and cached [`DisplayMap`].
#[derive(Clone, Debug)]
pub struct WindowState {
    /// Window identifier.
    pub id: WindowId,
    /// Currently displayed buffer ID.
    pub buffer_id: BufferId,
    /// Cursor offset in characters within the buffer.
    pub cursor: CharIdx,
    /// Topmost visible visual row.
    pub top_visual_row: VisualRow,
    /// Leftmost visible display column.
    pub left_col: DisplayCol,
    /// Window-local display options.
    pub options: WindowOptions,
    /// Text viewport dimensions `(cols, rows)`.
    viewport: (u16, u16),
    display_map: Arc<DisplayMap>,
    cached_buffer_id: BufferId,
    cached_version: BufferVersion,
    cached_params: (u16, bool, bool, u8),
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
            cursor: CharIdx(0),
            top_visual_row: VisualRow(0),
            left_col: DisplayCol(0),
            options,
            viewport,
            display_map: Arc::new(DisplayMap::new()),
            cached_buffer_id: BufferId(0),
            cached_version: BufferVersion(u64::MAX),
            cached_params: (0, false, false, 0),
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

/// Central headless editor state owning buffers, windows, tabs, and clipboard.
pub struct EditorState {
    buffers: BTreeMap<BufferId, Buffer>,
    windows: BTreeMap<WindowId, WindowState>,
    tabs: BTreeMap<TabId, Vec<WindowId>>,
    active_window: WindowId,
    active_tab: TabId,
    next_buffer_id: u64,
    clipboard: Box<dyn Clipboard>,
    floats: Vec<FloatSnapshot>,
    default_options: WindowOptions,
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

        Self {
            buffers,
            windows,
            tabs,
            active_window: win_id,
            active_tab: tab_id,
            next_buffer_id: 2,
            clipboard,
            floats: Vec::new(),
            default_options: options,
        }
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

    /// Returns all open buffer IDs.
    pub fn buffer_ids(&self) -> impl Iterator<Item = BufferId> + '_ {
        self.buffers.keys().copied()
    }

    /// Returns all tab IDs and their window lists.
    #[must_use]
    pub const fn tabs(&self) -> &BTreeMap<TabId, Vec<WindowId>> {
        &self.tabs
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
        let cursor_after = tx.cursor_after;
        let edits = {
            let buf = self
                .buffers
                .get_mut(&buffer_id)
                .ok_or(TxError::OutOfBounds { offset: 0, len: 0 })?;
            buf.commit(tx)?
        };

        let active_wid = self.active_window;
        let max_char = self.buffers[&buffer_id].len_chars();
        if let Some(win) = self.windows.get_mut(&active_wid)
            && win.buffer_id == buffer_id
            && let Some(c) = cursor_after
        {
            win.cursor = CharIdx(c.0.min(max_char));
        }

        self.sync_windows_for_buffer(buffer_id);
        Ok(edits)
    }

    /// Undoes the latest entry on the active buffer and updates cursor/display map.
    pub fn undo_active(&mut self) -> Result<Option<UndoOutcome>, TxError> {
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
        }
        Ok(outcome)
    }

    /// Redoes the latest undone entry on the active buffer and updates cursor/display map.
    pub fn redo_active(&mut self) -> Result<Option<UndoOutcome>, TxError> {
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
        win.cursor = clamped;
        let buf = &self.buffers[&bid];
        rebuild_window_display_map(win, buf);
        ensure_cursor_visible_in_window(win, buf);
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
        win.viewport = (cols, rows);
        let buf = &self.buffers[&bid];
        rebuild_window_display_map(win, buf);
        ensure_cursor_visible_in_window(win, buf);
    }

    /// Toggles soft-wrap on the active window and returns the new `wrap` value.
    pub fn toggle_wrap(&mut self) -> bool {
        let bid = self.active_buffer_id();
        let win = self.windows.get_mut(&self.active_window).unwrap();
        win.options.wrap = !win.options.wrap;
        let new_val = win.options.wrap;
        let buf = &self.buffers[&bid];
        rebuild_window_display_map(win, buf);
        ensure_cursor_visible_in_window(win, buf);
        new_val
    }

    /// Replaces the active window's [`WindowOptions`] and refreshes its [`DisplayMap`].
    pub fn set_window_options(&mut self, options: WindowOptions) {
        let bid = self.active_buffer_id();
        let win = self.windows.get_mut(&self.active_window).unwrap();
        win.options = options;
        let buf = &self.buffers[&bid];
        rebuild_window_display_map(win, buf);
        ensure_cursor_visible_in_window(win, buf);
    }

    /// Updates default [`WindowOptions`] used for newly created windows and applies them
    /// to the active window.
    pub fn apply_default_options(&mut self, options: WindowOptions) {
        self.default_options = options.clone();
        self.set_window_options(options);
    }

    /// Produces an immutable [`RenderSnapshot`] of the active window and buffer.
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
            mode: mode.to_owned(),
        }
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
            }
        }

        new_id
    }

    fn focus_buffer_in_active_window(&mut self, buffer_id: BufferId) {
        let win = self.windows.get_mut(&self.active_window).unwrap();
        let buf = &self.buffers[&buffer_id];
        if win.buffer_id != buffer_id {
            win.buffer_id = buffer_id;
            win.cursor = CharIdx(0);
            win.top_visual_row = VisualRow(0);
            win.left_col = DisplayCol(0);
        } else {
            win.cursor = CharIdx(win.cursor.0.min(buf.len_chars()));
        }
        rebuild_window_display_map(win, buf);
        ensure_cursor_visible_in_window(win, buf);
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
}

fn cursor_row_byte_col_for(cursor: CharIdx, buf: &Buffer) -> (BufferRow, usize) {
    let rope = buf.rope();
    let clamped_char = cursor.0.min(rope.len_chars());
    let row = rope.char_to_line(clamped_char);
    let line_start_byte = rope.line_to_byte(row);
    let cursor_byte = rope.char_to_byte(clamped_char);
    (BufferRow(row), cursor_byte.saturating_sub(line_start_byte))
}

fn rebuild_window_display_map(win: &mut WindowState, buf: &Buffer) {
    let params = (
        win.viewport.0,
        win.options.wrap,
        win.options.breakindent,
        win.options.tabstop,
    );
    if win.cached_buffer_id == win.buffer_id
        && win.cached_version == buf.version()
        && win.cached_params == params
    {
        return;
    }

    let mut dm = (*win.display_map).clone();
    dm.rebuild(
        buf.rope(),
        win.viewport.0,
        win.options.wrap,
        win.options.breakindent,
        win.options.tabstop,
    );
    win.display_map = Arc::new(dm);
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
}
