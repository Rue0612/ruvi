//! Floating rounded file tree explorer (`T2.6`).
//!
//! Provides a synchronous, cross-platform floating file explorer (`\`) with:
//! - Extensible [`FileBadgeProvider`], [`FileRenameHook`], and [`TrashBackend`] seams
//! - Scoped [`KeyScope::Popup`] keymap resolution isolated from [`ruvi_modal::ModalEngine`]
//! - Safe filesystem CRUD (`a` create, `r` rename, `d` trash delete, `c`/`x`/`p` copy/cut/paste,
//!   `y` yank path, `H` toggle dotfiles, `/` incremental filter, `R` refresh)
//! - Rounded floating window rendering into [`CellGrid`] with C0/C1/BiDi sanitization

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use compact_str::CompactString;
use ruvi_core::display_map::{char_display_width, grapheme_display_width};
use ruvi_core::editor::{FloatId, FloatSnapshot};
use ruvi_modal::{
    Action, CommandId, KeyCode, KeyPress, KeyResolution, KeyScope, KeymapRegistry, Mode,
};
use crate::plugin::{HostRequest, LoadOn, Plugin, PluginContext, PluginSpec};
use ruvi_tui::ui::{
    CellGrid, CellModifiers, Color, CursorShape, FileIconKind, MouseButton, MouseEvent, MouseKind,
    UiTheme, draw_rounded_box, sanitize_text,
};

const MAX_RENDER_WIDTH: u16 = 64;
const MIN_RENDER_WIDTH: u16 = 30;
const MIN_RENDER_HEIGHT: u16 = 10;
/// Entries moved per mouse wheel notch inside the tree.
const MOUSE_WHEEL_ENTRIES: usize = 3;
/// Status hint shown on right click (the tree has no context menu yet).
const RIGHT_CLICK_HINT: &str =
    "a:new r:rename d:trash c:copy x:cut p:paste y:yank-path H:hidden /:filter";

/// Semantic kind for a [`FileBadge`] displayed next to a tree entry.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileBadgeKind {
    /// File is untracked in version control.
    GitUntracked,
    /// File has unstaged modifications.
    GitModified,
    /// File has staged modifications.
    GitStaged,
    /// File has merge conflicts.
    GitConflict,
    /// File is ignored by version control.
    GitIgnored,
    /// LSP hint diagnostic.
    DiagHint,
    /// LSP info diagnostic.
    DiagInfo,
    /// LSP warning diagnostic.
    DiagWarn,
    /// LSP error diagnostic.
    DiagError,
    /// Custom plugin-defined badge.
    Custom,
}

/// Visual badge indicator attached to a file or directory in [`FileTree`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileBadge {
    /// Short badge symbol rendered right-aligned (e.g. `"M"`, `"E"`, `"?"`).
    pub symbol: CompactString,
    /// Semantic badge category used for theme coloring.
    pub kind: FileBadgeKind,
    /// Display priority; higher values win when multiple providers return a badge.
    pub priority: u8,
}

/// Extensible provider supplying Git, diagnostic, or custom badges per tree path.
pub trait FileBadgeProvider: Send + Sync {
    /// Returns an optional [`FileBadge`] for `path`.
    fn badge_for(&self, path: &Path, is_dir: bool) -> Option<FileBadge>;
}

/// Extensible hook notified before and after [`FileTree`] renames or moves a path.
pub trait FileRenameHook: Send + Sync {
    /// Called prior to renaming `old_path` to `new_path`. Returning `Err` aborts the rename.
    fn will_rename(&self, old_path: &Path, new_path: &Path) -> Result<(), String>;
    /// Called immediately after `old_path` has been renamed to `new_path` on disk.
    fn did_rename(&self, old_path: &Path, new_path: &Path);
}

/// Abstraction over OS trash deletion so unit tests can inject deterministic mocks.
pub trait TrashBackend: Send + Sync {
    /// Moves `path` to the OS trash/recycle bin.
    fn trash(&self, path: &Path) -> Result<(), String>;
}

/// Default [`TrashBackend`] delegating to [`trash::delete`].
#[derive(Clone, Copy, Debug, Default)]
pub struct OsTrashBackend;

impl TrashBackend for OsTrashBackend {
    fn trash(&self, path: &Path) -> Result<(), String> {
        trash::delete(path).map_err(|err| err.to_string())
    }
}

/// Host-observable outcome emitted by [`FileTree`] actions and prompts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileTreeOutcome {
    /// No host side effect required.
    None,
    /// The file tree overlay closed.
    Close,
    /// User activated a file to open in the active editor window.
    OpenFile(PathBuf),
    /// User yanked an entry's path (`y`) for clipboard/register storage.
    YankPath(String),
    /// An entry was renamed or moved on disk.
    Renamed {
        /// Original filesystem path before rename/move.
        old_path: PathBuf,
        /// New filesystem path after rename/move.
        new_path: PathBuf,
    },
    /// An entry was moved to trash (`d`).
    Deleted(PathBuf),
    /// Informational or error status message produced by a tree operation.
    Message(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FileTreeEntry {
    path: PathBuf,
    name: String,
    is_dir: bool,
    depth: usize,
    expanded: bool,
    direct_match: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TreeClipboard {
    Copy(PathBuf),
    Cut(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PromptState {
    Create {
        base_dir: PathBuf,
        input: String,
        cursor: usize,
    },
    Rename {
        target: PathBuf,
        input: String,
        cursor: usize,
    },
    DeleteConfirm {
        target: PathBuf,
        is_dir: bool,
    },
    Filter {
        input: String,
        cursor: usize,
    },
}

/// Floating rounded directory explorer overlay (`\`).
#[allow(dead_code)]
pub struct FileTree {
    root: PathBuf,
    float_id: FloatId,
    have_nerd_font: bool,
    open: bool,
    show_hidden: bool,
    filter_query: String,
    entries: Vec<FileTreeEntry>,
    expanded_dirs: BTreeSet<PathBuf>,
    selected: usize,
    scroll_offset: usize,
    pending_keys: Vec<KeyPress>,
    prompt: Option<PromptState>,
    clipboard: Option<TreeClipboard>,
    status_message: Option<String>,
    badge_providers: Vec<Arc<dyn FileBadgeProvider>>,
    rename_hooks: Vec<Arc<dyn FileRenameHook>>,
    trash_backend: Box<dyn TrashBackend>,
}

#[allow(dead_code)]
impl FileTree {
    /// Creates a new closed [`FileTree`] rooted at `root` bound to `float_id`.
    #[must_use]
    pub fn new(root: PathBuf, float_id: FloatId, have_nerd_font: bool) -> Self {
        Self {
            root,
            float_id,
            have_nerd_font,
            open: false,
            show_hidden: false,
            filter_query: String::new(),
            entries: Vec::new(),
            expanded_dirs: BTreeSet::new(),
            selected: 0,
            scroll_offset: 0,
            pending_keys: Vec::new(),
            prompt: None,
            clipboard: None,
            status_message: None,
            badge_providers: Vec::new(),
            rename_hooks: Vec::new(),
            trash_backend: Box::new(OsTrashBackend),
        }
    }

    /// Registers Global Normal (`\`) and `KeyScope::Popup(float_id)` bindings in `registry`.
    pub fn register_keymaps(registry: &mut KeymapRegistry, float_id: FloatId) {
        let _ = registry.bind_notation(
            KeyScope::Global(Mode::Normal),
            "<Bslash>",
            Action::Custom(CommandId::new("file_tree.toggle")),
            "Toggle file tree",
        );

        let popup = KeyScope::Popup(float_id);
        let bindings: &[(&str, &str, &str)] = &[
            ("<Bslash>", "file_tree.close", "Close file tree"),
            ("q", "file_tree.close", "Close file tree"),
            ("<Esc>", "file_tree.close", "Close file tree"),
            ("j", "file_tree.down", "Move down"),
            ("<Down>", "file_tree.down", "Move down"),
            ("k", "file_tree.up", "Move up"),
            ("<Up>", "file_tree.up", "Move up"),
            ("gg", "file_tree.top", "Jump to top"),
            ("G", "file_tree.bottom", "Jump to bottom"),
            ("<CR>", "file_tree.activate", "Open file or toggle folder"),
            ("l", "file_tree.activate", "Open file or toggle folder"),
            ("o", "file_tree.activate", "Open file or toggle folder"),
            (
                "h",
                "file_tree.collapse_or_parent",
                "Collapse folder or go to parent",
            ),
            (
                "<BS>",
                "file_tree.collapse_or_parent",
                "Collapse folder or go to parent",
            ),
            ("a", "file_tree.create", "Create file or directory"),
            ("r", "file_tree.rename", "Rename entry"),
            ("d", "file_tree.delete", "Move entry to trash"),
            ("c", "file_tree.copy", "Copy entry"),
            ("x", "file_tree.cut", "Cut entry"),
            ("p", "file_tree.paste", "Paste entry"),
            ("y", "file_tree.yank_path", "Yank entry path"),
            ("H", "file_tree.toggle_hidden", "Toggle hidden dotfiles"),
            ("/", "file_tree.filter", "Filter entries"),
            ("R", "file_tree.refresh", "Refresh file tree"),
        ];

        for &(notation, cmd, desc) in bindings {
            let _ = registry.bind_notation(
                popup.clone(),
                notation,
                Action::Custom(CommandId::new(cmd)),
                desc,
            );
        }
    }

    /// Returns `true` when the file tree popup is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// Opens the file tree (optionally switching root directory) and refreshes entries.
    pub fn open(&mut self, root: Option<PathBuf>) {
        if let Some(new_root) = root {
            self.set_root_internal(new_root);
        }
        self.open = true;
        self.pending_keys.clear();
        self.prompt = None;
        self.refresh();
    }

    /// Closes the file tree overlay and clears transient prompt/pending state.
    pub fn close(&mut self) {
        self.open = false;
        self.pending_keys.clear();
        self.prompt = None;
    }

    /// Toggles the file tree open or closed.
    pub fn toggle(&mut self, root: Option<PathBuf>) {
        if self.open {
            if let Some(new_root) = root
                && new_root != self.root
            {
                self.set_root_internal(new_root);
                self.refresh();
                return;
            }
            self.close();
        } else {
            self.open(root);
        }
    }

    /// Returns the [`FloatId`] associated with this file tree popup.
    #[must_use]
    pub const fn float_id(&self) -> FloatId {
        self.float_id
    }

    /// Returns the current root directory of the tree.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns the currently selected entry path, if any.
    #[must_use]
    pub fn selected_path(&self) -> Option<&Path> {
        self.entries.get(self.selected).map(|e| e.path.as_path())
    }

    /// Returns all currently visible paths in display order.
    #[must_use]
    pub fn visible_paths(&self) -> Vec<PathBuf> {
        self.entries.iter().map(|e| e.path.clone()).collect()
    }

    /// Returns the current status/feedback message, if any.
    #[must_use]
    pub fn status_message(&self) -> Option<&str> {
        self.status_message.as_deref()
    }

    /// Returns the active substring filter query.
    #[must_use]
    pub fn filter_query(&self) -> &str {
        &self.filter_query
    }

    /// Returns `true` when hidden dotfiles are currently shown.
    #[must_use]
    pub const fn show_hidden(&self) -> bool {
        self.show_hidden
    }

    /// Returns `true` when an inline prompt (`a`/`r`/`d`/`/`) is currently active.
    #[must_use]
    pub const fn is_prompt_active(&self) -> bool {
        self.prompt.is_some()
    }

    /// Registers a [`FileBadgeProvider`] queried during rendering.
    pub fn register_badge_provider(&mut self, provider: Arc<dyn FileBadgeProvider>) {
        self.badge_providers.push(provider);
    }

    /// Registers a [`FileRenameHook`] invoked around rename/cut-paste operations.
    pub fn register_rename_hook(&mut self, hook: Arc<dyn FileRenameHook>) {
        self.rename_hooks.push(hook);
    }

    /// Replaces the [`TrashBackend`] used by `d` delete confirmation.
    pub fn set_trash_backend(&mut self, backend: Box<dyn TrashBackend>) {
        self.trash_backend = backend;
    }

    /// Handles a key press while an inline prompt (`a`/`r`/`d`/`/`) is active.
    pub fn handle_prompt_key(&mut self, key: KeyPress) -> FileTreeOutcome {
        let key = key.normalized();
        let Some(mut prompt) = self.prompt.take() else {
            return FileTreeOutcome::None;
        };

        match &mut prompt {
            PromptState::DeleteConfirm { target, .. } => match key.code {
                KeyCode::Char('y' | 'Y') | KeyCode::Enter if key.modifiers.is_empty() => {
                    let target_path = target.clone();
                    self.execute_delete(target_path)
                }
                KeyCode::Char('n' | 'N' | 'q') | KeyCode::Esc => {
                    self.status_message = Some("Delete cancelled".to_owned());
                    FileTreeOutcome::None
                }
                KeyCode::Char('c') if key.modifiers.ctrl => {
                    self.status_message = Some("Delete cancelled".to_owned());
                    FileTreeOutcome::None
                }
                _ => {
                    self.prompt = Some(prompt);
                    FileTreeOutcome::None
                }
            },
            PromptState::Create {
                base_dir,
                input,
                cursor,
            } => {
                if is_cancel_key(key) {
                    return FileTreeOutcome::None;
                }
                if key.code == KeyCode::Enter && key.modifiers.is_empty() {
                    let base = base_dir.clone();
                    let raw = input.clone();
                    return self.execute_create(&base, &raw);
                }
                apply_text_edit_key(input, cursor, key);
                self.prompt = Some(prompt);
                FileTreeOutcome::None
            }
            PromptState::Rename {
                target,
                input,
                cursor,
            } => {
                if is_cancel_key(key) {
                    return FileTreeOutcome::None;
                }
                if key.code == KeyCode::Enter && key.modifiers.is_empty() {
                    let old_path = target.clone();
                    let raw = input.clone();
                    return self.execute_rename(old_path, &raw);
                }
                apply_text_edit_key(input, cursor, key);
                self.prompt = Some(prompt);
                FileTreeOutcome::None
            }
            PromptState::Filter { input, cursor } => {
                if is_cancel_key(key) {
                    self.filter_query.clear();
                    self.refresh();
                    return FileTreeOutcome::None;
                }
                if key.code == KeyCode::Enter && key.modifiers.is_empty() {
                    self.filter_query = input.clone();
                    self.refresh();
                    return FileTreeOutcome::None;
                }
                if apply_text_edit_key(input, cursor, key) {
                    self.filter_query = input.clone();
                    self.refresh();
                    self.select_first_direct_match();
                }
                self.prompt = Some(prompt);
                FileTreeOutcome::None
            }
        }
    }

    /// Resolves `key` exclusively against `KeyScope::Popup(self.float_id)` in `registry`
    /// (preserving local `gg` pending state) without touching `ModalEngine`.
    pub fn handle_popup_key(&mut self, key: KeyPress, registry: &KeymapRegistry) -> FileTreeOutcome {
        if self.is_prompt_active() {
            return self.handle_prompt_key(key);
        }

        let key = key.normalized();
        let scopes = [KeyScope::Popup(self.float_id)];

        if self.pending_keys.is_empty() {
            match registry.resolve(&scopes, &[key]) {
                KeyResolution::Exact(Action::Custom(cmd)) => self.handle_command(&cmd),
                KeyResolution::Exact(_) | KeyResolution::Unmatched => FileTreeOutcome::None,
                KeyResolution::Pending => {
                    self.pending_keys.push(key);
                    FileTreeOutcome::None
                }
            }
        } else {
            let mut candidate = self.pending_keys.clone();
            candidate.push(key);
            match registry.resolve(&scopes, &candidate) {
                KeyResolution::Exact(Action::Custom(cmd)) => {
                    self.pending_keys.clear();
                    self.handle_command(&cmd)
                }
                KeyResolution::Exact(_) => {
                    self.pending_keys.clear();
                    FileTreeOutcome::None
                }
                KeyResolution::Pending => {
                    self.pending_keys = candidate;
                    FileTreeOutcome::None
                }
                KeyResolution::Unmatched => {
                    let prev = std::mem::take(&mut self.pending_keys);
                    if let Some(Action::Custom(cmd)) = registry.resolve_exact(&scopes, &prev) {
                        let first_outcome = self.handle_command(&cmd);
                        if !self.open || !matches!(first_outcome, FileTreeOutcome::None) {
                            return first_outcome;
                        }
                    }
                    self.handle_popup_key(key, registry)
                }
            }
        }
    }

    /// Executes a `file_tree.*` [`CommandId`] and returns the resulting [`FileTreeOutcome`].
    pub fn handle_command(&mut self, cmd: &CommandId) -> FileTreeOutcome {
        match cmd.as_str() {
            "file_tree.toggle" => {
                let was_open = self.open;
                self.toggle(None);
                if was_open {
                    FileTreeOutcome::Close
                } else {
                    FileTreeOutcome::None
                }
            }
            "file_tree.close" => {
                self.close();
                FileTreeOutcome::Close
            }
            "file_tree.down" => {
                if !self.entries.is_empty() && self.selected + 1 < self.entries.len() {
                    self.selected += 1;
                }
                FileTreeOutcome::None
            }
            "file_tree.up" => {
                self.selected = self.selected.saturating_sub(1);
                FileTreeOutcome::None
            }
            "file_tree.top" => {
                self.selected = 0;
                FileTreeOutcome::None
            }
            "file_tree.bottom" => {
                self.selected = self.entries.len().saturating_sub(1);
                FileTreeOutcome::None
            }
            "file_tree.activate" => self.activate_selected(),
            "file_tree.collapse_or_parent" => {
                self.collapse_or_parent();
                FileTreeOutcome::None
            }
            "file_tree.create" => {
                let base_dir = match self.entries.get(self.selected) {
                    Some(entry) if entry.is_dir && entry.expanded => entry.path.clone(),
                    Some(entry) => entry
                        .path
                        .parent()
                        .map_or_else(|| self.root.clone(), Path::to_path_buf),
                    None => self.root.clone(),
                };
                self.pending_keys.clear();
                self.prompt = Some(PromptState::Create {
                    base_dir,
                    input: String::new(),
                    cursor: 0,
                });
                FileTreeOutcome::None
            }
            "file_tree.rename" => {
                if let Some(entry) = self.entries.get(self.selected) {
                    let input = entry.name.clone();
                    let cursor = input.len();
                    self.pending_keys.clear();
                    self.prompt = Some(PromptState::Rename {
                        target: entry.path.clone(),
                        input,
                        cursor,
                    });
                }
                FileTreeOutcome::None
            }
            "file_tree.delete" => {
                if let Some(entry) = self.entries.get(self.selected) {
                    self.pending_keys.clear();
                    self.prompt = Some(PromptState::DeleteConfirm {
                        target: entry.path.clone(),
                        is_dir: entry.is_dir,
                    });
                }
                FileTreeOutcome::None
            }
            "file_tree.copy" => {
                if let Some(entry) = self.entries.get(self.selected) {
                    self.clipboard = Some(TreeClipboard::Copy(entry.path.clone()));
                    let msg = format!("Copy: {}", entry.name);
                    self.status_message = Some(msg.clone());
                    FileTreeOutcome::Message(msg)
                } else {
                    FileTreeOutcome::None
                }
            }
            "file_tree.cut" => {
                if let Some(entry) = self.entries.get(self.selected) {
                    self.clipboard = Some(TreeClipboard::Cut(entry.path.clone()));
                    let msg = format!("Cut: {}", entry.name);
                    self.status_message = Some(msg.clone());
                    FileTreeOutcome::Message(msg)
                } else {
                    FileTreeOutcome::None
                }
            }
            "file_tree.paste" => self.execute_paste(),
            "file_tree.yank_path" => {
                if let Some(entry) = self.entries.get(self.selected) {
                    let path_str = entry.path.to_string_lossy().into_owned();
                    self.status_message = Some(format!("Yanked {path_str}"));
                    FileTreeOutcome::YankPath(path_str)
                } else {
                    FileTreeOutcome::None
                }
            }
            "file_tree.toggle_hidden" => {
                self.show_hidden = !self.show_hidden;
                self.refresh();
                FileTreeOutcome::None
            }
            "file_tree.filter" => {
                let input = self.filter_query.clone();
                let cursor = input.len();
                self.pending_keys.clear();
                self.prompt = Some(PromptState::Filter { input, cursor });
                FileTreeOutcome::None
            }
            "file_tree.refresh" => {
                self.refresh();
                FileTreeOutcome::None
            }
            _ => FileTreeOutcome::None,
        }
    }

    /// Handles a mouse event while the tree is open, using the same geometry as
    /// [`Self::render_into_grid`] for a `term_cols` x `term_rows` screen.
    ///
    /// - Left click on an entry selects it and activates it (open file / toggle folder).
    /// - Right click on an entry selects it and shows the entry actions as a status hint.
    /// - Wheel inside the popup moves the selection.
    /// - Left click outside the popup closes the tree.
    ///
    /// Returns `None` when the event changed nothing (no redraw needed).
    pub fn handle_mouse(
        &mut self,
        mouse: MouseEvent,
        term_cols: u16,
        term_rows: u16,
    ) -> Option<FileTreeOutcome> {
        if !self.open || self.is_prompt_active() || term_cols < 4 || term_rows < 4 {
            return None;
        }
        let geom = compute_float_geometry(term_cols, term_rows);
        let inside = mouse.column >= geom.col
            && mouse.column < geom.col.saturating_add(geom.width)
            && mouse.row >= geom.row
            && mouse.row < geom.row.saturating_add(geom.height);

        match mouse.kind {
            MouseKind::Down(MouseButton::Left) if !inside => {
                self.close();
                Some(FileTreeOutcome::Close)
            }
            MouseKind::Down(MouseButton::Left) => {
                let idx = self.entry_at(mouse.column, mouse.row, term_cols, term_rows)?;
                self.pending_keys.clear();
                self.selected = idx;
                let outcome = self.activate_selected();
                Some(outcome)
            }
            MouseKind::Down(MouseButton::Right) => {
                let idx = self.entry_at(mouse.column, mouse.row, term_cols, term_rows)?;
                self.pending_keys.clear();
                self.selected = idx;
                self.status_message = Some(RIGHT_CLICK_HINT.to_owned());
                Some(FileTreeOutcome::Message(RIGHT_CLICK_HINT.to_owned()))
            }
            MouseKind::ScrollDown | MouseKind::ScrollUp if inside => {
                if self.entries.is_empty() {
                    return None;
                }
                let before = self.selected;
                self.selected = if matches!(mouse.kind, MouseKind::ScrollDown) {
                    (self.selected + MOUSE_WHEEL_ENTRIES).min(self.entries.len() - 1)
                } else {
                    self.selected.saturating_sub(MOUSE_WHEEL_ENTRIES)
                };
                let list_rows = self.list_rows(term_cols, term_rows);
                self.scroll_offset = effective_scroll(
                    self.scroll_offset,
                    self.selected,
                    self.entries.len(),
                    list_rows,
                );
                (self.selected != before).then_some(FileTreeOutcome::None)
            }
            _ => None,
        }
    }

    /// Number of entry rows the popup shows on a `term_cols` x `term_rows` screen.
    fn list_rows(&self, term_cols: u16, term_rows: u16) -> usize {
        let geom = compute_float_geometry(term_cols, term_rows);
        let inner_rows = usize::from(geom.height.saturating_sub(2));
        if self.has_bottom_bar() && inner_rows >= 2 {
            inner_rows - 1
        } else {
            inner_rows
        }
    }

    /// Maps a screen cell to the index of the entry drawn there, if any. Also pins the
    /// current scroll so selecting a visible entry never makes the list jump.
    fn entry_at(&mut self, col: u16, row: u16, term_cols: u16, term_rows: u16) -> Option<usize> {
        let geom = compute_float_geometry(term_cols, term_rows);
        let inner_left = geom.col.saturating_add(1);
        let inner_right = geom.col.saturating_add(geom.width).saturating_sub(1);
        let first_row = geom.row.saturating_add(1);
        if col < inner_left || col >= inner_right || row < first_row {
            return None;
        }
        let list_rows = self.list_rows(term_cols, term_rows);
        let rel = usize::from(row - first_row);
        if rel >= list_rows {
            return None;
        }
        let scroll = effective_scroll(
            self.scroll_offset,
            self.selected,
            self.entries.len(),
            list_rows,
        );
        let idx = scroll + rel;
        if idx >= self.entries.len() {
            return None;
        }
        self.scroll_offset = scroll;
        Some(idx)
    }

    /// Computes a [`FloatSnapshot`] compatible with `EditorState::set_floats` and
    /// `render_snapshot_to_grid`.
    #[must_use]
    pub fn to_float_snapshot(&self, term_cols: u16, term_rows: u16) -> FloatSnapshot {
        let geom = compute_float_geometry(term_cols, term_rows);
        let inner_rows = usize::from(geom.height.saturating_sub(2));
        let inner_cols = usize::from(geom.width.saturating_sub(2));
        let has_bottom_bar = self.has_bottom_bar() && inner_rows >= 2;
        let list_rows = if has_bottom_bar {
            inner_rows.saturating_sub(1)
        } else {
            inner_rows
        };

        let scroll = effective_scroll(self.scroll_offset, self.selected, self.entries.len(), list_rows);
        let mut lines = Vec::with_capacity(inner_rows);

        for entry in self.entries.iter().skip(scroll).take(list_rows) {
            let mut line = String::new();
            for _ in 0..entry.depth {
                line.push_str("  ");
            }
            line.push_str(&self.entry_icon(entry));
            line.push_str(&sanitize_text(&entry.name));

            if let Some(badge) = self.highest_priority_badge(&entry.path, entry.is_dir) {
                let clean_badge = sanitize_text(badge.symbol.as_str());
                let badge_width = display_width(clean_badge.as_ref());
                let line_width = display_width(&line);
                if inner_cols > badge_width + 1 && line_width + 1 + badge_width <= inner_cols {
                    let pad = inner_cols - line_width - badge_width;
                    for _ in 0..pad {
                        line.push(' ');
                    }
                    line.push_str(clean_badge.as_ref());
                } else if !clean_badge.is_empty() {
                    line.push(' ');
                    line.push_str(clean_badge.as_ref());
                }
            }
            lines.push(line);
        }

        if has_bottom_bar {
            while lines.len() < list_rows {
                lines.push(String::new());
            }
            lines.push(self.format_bottom_bar_text());
        }

        FloatSnapshot {
            id: self.float_id,
            title: Some(self.box_title()),
            lines,
            row: geom.row,
            col: geom.col,
            width: geom.width,
            height: geom.height,
        }
    }

    /// Renders the rounded floating File Tree directly into `grid` using `theme`.
    ///
    /// Hides the terminal cursor while browsing (`!is_prompt_active()`) and places a
    /// [`CursorShape::Bar`] cursor at the active prompt input column when prompting.
    pub fn render_into_grid(&self, grid: &mut CellGrid, theme: &UiTheme) {
        if !self.open {
            return;
        }
        let term_cols = grid.width();
        let term_rows = grid.height();
        if term_cols < 4 || term_rows < 4 {
            grid.set_cursor(None, CursorShape::Block);
            return;
        }

        let geom = compute_float_geometry(term_cols, term_rows);
        let title = self.box_title();
        draw_rounded_box(
            grid,
            geom.row,
            geom.col,
            geom.width,
            geom.height,
            Some(&title),
            theme.float_border_fg,
            theme.float_bg,
        );

        let inner_rows = usize::from(geom.height.saturating_sub(2));
        let inner_cols = usize::from(geom.width.saturating_sub(2));
        if inner_rows == 0 || inner_cols == 0 {
            grid.set_cursor(None, CursorShape::Block);
            return;
        }

        let has_bottom_bar = self.has_bottom_bar() && inner_rows >= 2;
        let list_rows = if has_bottom_bar {
            inner_rows.saturating_sub(1)
        } else {
            inner_rows
        };

        let scroll = effective_scroll(self.scroll_offset, self.selected, self.entries.len(), list_rows);

        for (vis_idx, entry) in self
            .entries
            .iter()
            .skip(scroll)
            .take(list_rows)
            .enumerate()
        {
            let entry_idx = scroll + vis_idx;
            let row = geom
                .row
                .saturating_add(1 + u16::try_from(vis_idx).unwrap_or(0));
            if row >= grid.height() {
                break;
            }

            let is_selected = entry_idx == self.selected;
            let row_bg = if is_selected {
                theme.cursorline_bg
            } else {
                theme.float_bg
            };

            for offset in 0..inner_cols {
                let c = geom
                    .col
                    .saturating_add(1 + u16::try_from(offset).unwrap_or(0));
                if c >= grid.width() {
                    break;
                }
                grid.set_cell_with_char(row, c, ' ', theme.float_fg, row_bg, None, CellModifiers::NONE);
            }

            let badge = self.highest_priority_badge(&entry.path, entry.is_dir);
            let badge_text = badge
                .as_ref()
                .map(|b| sanitize_text(b.symbol.as_str()).into_owned())
                .unwrap_or_default();
            let badge_width = display_width(&badge_text);
            let reserved_right = if badge_width > 0 && inner_cols > badge_width + 2 {
                badge_width + 1
            } else {
                0
            };
            let max_text_cols = inner_cols.saturating_sub(reserved_right);

            let mut col_off = (entry.depth * 2).min(max_text_cols);

            let icon = self.entry_icon(entry);
            let icon_fg = if entry.is_dir {
                theme.statusline_mode_bg
            } else if badge
                .as_ref()
                .is_some_and(|b| b.kind == FileBadgeKind::GitIgnored)
            {
                theme.gutter_fg
            } else {
                theme.file_icons.get(file_icon(&entry.name).1)
            };
            let name_fg = if entry.is_dir {
                theme.float_title_fg
            } else if badge
                .as_ref()
                .is_some_and(|b| b.kind == FileBadgeKind::GitIgnored)
            {
                theme.gutter_fg
            } else {
                theme.float_fg
            };
            let name_mods = if is_selected || entry.is_dir {
                CellModifiers::BOLD
            } else {
                CellModifiers::NONE
            };

            col_off = write_sanitized_graphemes(
                grid,
                row,
                geom.col + 1,
                col_off,
                max_text_cols,
                &icon,
                icon_fg,
                row_bg,
                CellModifiers::NONE,
            );
            let _ = write_sanitized_graphemes(
                grid,
                row,
                geom.col + 1,
                col_off,
                max_text_cols,
                &entry.name,
                name_fg,
                row_bg,
                name_mods,
            );

            if reserved_right > 0
                && let Some(ref b) = badge
            {
                let start_off = inner_cols.saturating_sub(badge_width);
                let b_fg = badge_color(b.kind, theme);
                let _ = write_sanitized_graphemes(
                    grid,
                    row,
                    geom.col + 1,
                    start_off,
                    inner_cols,
                    &badge_text,
                    b_fg,
                    row_bg,
                    CellModifiers::BOLD,
                );
            }
        }

        if has_bottom_bar {
            let bottom_row = geom
                .row
                .saturating_add(1 + u16::try_from(list_rows).unwrap_or(0));
            if bottom_row < grid.height() {
                for offset in 0..inner_cols {
                    let c = geom
                        .col
                        .saturating_add(1 + u16::try_from(offset).unwrap_or(0));
                    if c < grid.width() {
                        grid.set_cell_with_char(
                            bottom_row,
                            c,
                            ' ',
                            theme.cmdline_fg,
                            theme.float_bg,
                            None,
                            CellModifiers::NONE,
                        );
                    }
                }
                let bar_text = self.format_bottom_bar_text();
                let _ = write_sanitized_graphemes(
                    grid,
                    bottom_row,
                    geom.col + 1,
                    0,
                    inner_cols,
                    &bar_text,
                    theme.cmdline_fg,
                    theme.float_bg,
                    CellModifiers::NONE,
                );

                if let Some((prefix_len, input_str, cursor_byte)) = self.active_text_prompt_cursor()
                {
                    let clean_prefix = sanitize_text(&input_str[..cursor_byte.min(input_str.len())]);
                    let cursor_off = prefix_len
                        .saturating_add(display_width(clean_prefix.as_ref()))
                        .min(inner_cols.saturating_sub(1));
                    let cursor_col = geom
                        .col
                        .saturating_add(1 + u16::try_from(cursor_off).unwrap_or(0));
                    grid.set_cursor(Some((bottom_row, cursor_col)), CursorShape::Bar);
                    return;
                }
            }
        }

        grid.set_cursor(None, CursorShape::Block);
    }

    fn set_root_internal(&mut self, new_root: PathBuf) {
        if new_root != self.root {
            self.root = new_root;
            self.expanded_dirs.clear();
            self.filter_query.clear();
            self.selected = 0;
            self.scroll_offset = 0;
        }
    }

    fn refresh(&mut self) {
        let prev_selected = self.entries.get(self.selected).map(|e| e.path.clone());
        let mut rebuilt = Vec::new();
        let mut visited = BTreeSet::new();
        if let Ok(canon) = fs::canonicalize(&self.root) {
            visited.insert(canon);
        }

        let query_lower = self.filter_query.to_lowercase();
        self.collect_dir_entries(&self.root, 0, &query_lower, &mut visited, &mut rebuilt);
        self.entries = rebuilt;

        if let Some(prev) = prev_selected
            && let Some(idx) = self.entries.iter().position(|e| e.path == prev)
        {
            self.selected = idx;
        } else if self.selected >= self.entries.len() {
            self.selected = self.entries.len().saturating_sub(1);
        }
    }

    fn collect_dir_entries(
        &self,
        dir: &Path,
        depth: usize,
        query_lower: &str,
        visited: &mut BTreeSet<PathBuf>,
        out: &mut Vec<FileTreeEntry>,
    ) -> bool {
        let Ok(read_dir) = fs::read_dir(dir) else {
            return false;
        };

        let mut items: Vec<(PathBuf, String, bool)> = Vec::new();
        for entry_res in read_dir {
            let Ok(entry) = entry_res else {
                continue;
            };
            let os_name = entry.file_name();
            let name = os_name.to_string_lossy().into_owned();
            if name == "." || name == ".." {
                continue;
            }
            if !self.show_hidden && name.starts_with('.') {
                continue;
            }
            let path = entry.path();
            let is_dir = match entry.file_type() {
                Ok(ft) if ft.is_dir() => true,
                Ok(ft) if ft.is_symlink() => fs::metadata(&path).is_ok_and(|m| m.is_dir()),
                _ => false,
            };
            items.push((path, name, is_dir));
        }

        items.sort_by(|( _, name_a, dir_a), (_, name_b, dir_b)| {
            dir_b
                .cmp(dir_a)
                .then_with(|| name_a.to_lowercase().cmp(&name_b.to_lowercase()))
                .then_with(|| name_a.cmp(name_b))
        });

        let mut any_match = false;
        for (path, name, is_dir) in items {
            let expanded = is_dir && self.expanded_dirs.contains(&path);
            let direct_match = query_lower.is_empty() || name.to_lowercase().contains(query_lower);

            let mut children = Vec::new();
            let mut child_matched = false;
            if expanded {
                let canon_opt = fs::canonicalize(&path).ok();
                let can_descend = canon_opt
                    .as_ref()
                    .is_none_or(|c| visited.insert(c.clone()));
                if can_descend {
                    child_matched =
                        self.collect_dir_entries(&path, depth + 1, query_lower, visited, &mut children);
                    if let Some(c) = canon_opt {
                        visited.remove(&c);
                    }
                }
            }

            if query_lower.is_empty() || direct_match || child_matched {
                any_match = true;
                out.push(FileTreeEntry {
                    path,
                    name,
                    is_dir,
                    depth,
                    expanded,
                    direct_match,
                });
                out.extend(children);
            }
        }
        any_match
    }

    fn select_first_direct_match(&mut self) {
        if let Some(idx) = self.entries.iter().position(|e| e.direct_match) {
            self.selected = idx;
        }
    }

    fn activate_selected(&mut self) -> FileTreeOutcome {
        let Some(entry) = self.entries.get(self.selected).cloned() else {
            return FileTreeOutcome::None;
        };
        if entry.is_dir {
            if self.expanded_dirs.contains(&entry.path) {
                self.expanded_dirs.remove(&entry.path);
            } else {
                self.expanded_dirs.insert(entry.path.clone());
            }
            self.refresh();
            self.select_path(&entry.path);
            FileTreeOutcome::None
        } else {
            FileTreeOutcome::OpenFile(entry.path)
        }
    }

    fn collapse_or_parent(&mut self) {
        let Some(entry) = self.entries.get(self.selected).cloned() else {
            return;
        };
        if entry.is_dir && entry.expanded {
            self.expanded_dirs.remove(&entry.path);
            self.refresh();
            self.select_path(&entry.path);
            return;
        }
        if entry.depth > 0
            && let Some(parent) = entry.path.parent()
        {
            let parent_buf = parent.to_path_buf();
            self.select_path(&parent_buf);
        }
    }

    fn select_path(&mut self, target: &Path) {
        if let Some(idx) = self.entries.iter().position(|e| e.path == target) {
            self.selected = idx;
        }
    }

    fn execute_create(&mut self, base_dir: &Path, raw_input: &str) -> FileTreeOutcome {
        let trimmed = raw_input.trim();
        let is_dir = trimmed.ends_with('/') || trimmed.ends_with('\\');
        let rel_str = trimmed.trim_end_matches(['/', '\\']);

        let rel_path = match validate_relative_create_path(rel_str) {
            Ok(p) => p,
            Err(msg) => {
                self.status_message = Some(msg.clone());
                return FileTreeOutcome::Message(msg);
            }
        };

        let target = base_dir.join(&rel_path);
        if target.symlink_metadata().is_ok() {
            let msg = format!("Target already exists: {}", target.display());
            self.status_message = Some(msg.clone());
            return FileTreeOutcome::Message(msg);
        }

        if is_dir {
            if let Err(err) = fs::create_dir_all(&target) {
                let msg = format!("Create dir failed: {err}");
                self.status_message = Some(msg.clone());
                return FileTreeOutcome::Message(msg);
            }
        } else {
            if let Some(parent) = target.parent()
                && let Err(err) = fs::create_dir_all(parent)
            {
                let msg = format!("Create parent dirs failed: {err}");
                self.status_message = Some(msg.clone());
                return FileTreeOutcome::Message(msg);
            }
            if let Err(err) = OpenOptions::new().write(true).create_new(true).open(&target) {
                let msg = format!("Create file failed: {err}");
                self.status_message = Some(msg.clone());
                return FileTreeOutcome::Message(msg);
            }
        }

        self.expand_ancestors(&target);
        self.refresh();
        self.select_path(&target);
        let msg = format!("Created {}", target.display());
        self.status_message = Some(msg.clone());
        FileTreeOutcome::Message(msg)
    }

    fn execute_rename(&mut self, old_path: PathBuf, raw_name: &str) -> FileTreeOutcome {
        let new_name = raw_name.trim();
        if let Err(msg) = validate_single_filename(new_name) {
            self.status_message = Some(msg.clone());
            return FileTreeOutcome::Message(msg);
        }

        let parent = old_path.parent().unwrap_or(&self.root);
        let new_path = parent.join(new_name);
        if new_path == old_path {
            return FileTreeOutcome::None;
        }
        if new_path.symlink_metadata().is_ok() {
            let msg = format!("Target already exists: {}", new_path.display());
            self.status_message = Some(msg.clone());
            return FileTreeOutcome::Message(msg);
        }

        for hook in &self.rename_hooks {
            if let Err(reason) = hook.will_rename(&old_path, &new_path) {
                self.status_message = Some(reason.clone());
                return FileTreeOutcome::Message(reason);
            }
        }

        if let Err(err) = fs::rename(&old_path, &new_path) {
            let msg = format!("Rename failed: {err}");
            self.status_message = Some(msg.clone());
            return FileTreeOutcome::Message(msg);
        }

        self.remap_tracked_paths(&old_path, &new_path);
        for hook in &self.rename_hooks {
            hook.did_rename(&old_path, &new_path);
        }

        self.refresh();
        self.select_path(&new_path);
        self.status_message = Some(format!("Renamed to {new_name}"));
        FileTreeOutcome::Renamed { old_path, new_path }
    }

    fn execute_delete(&mut self, target: PathBuf) -> FileTreeOutcome {
        match self.trash_backend.trash(&target) {
            Ok(()) => {
                self.remove_tracked_paths(&target);
                self.refresh();
                self.status_message = Some(format!("Trashed {}", target.display()));
                FileTreeOutcome::Deleted(target)
            }
            Err(err) => {
                let msg = format!("Trash failed: {err}");
                self.status_message = Some(msg.clone());
                FileTreeOutcome::Message(msg)
            }
        }
    }

    fn execute_paste(&mut self) -> FileTreeOutcome {
        let Some(clip) = self.clipboard.clone() else {
            let msg = "Clipboard is empty".to_owned();
            self.status_message = Some(msg.clone());
            return FileTreeOutcome::Message(msg);
        };

        let dest_dir = match self.entries.get(self.selected) {
            Some(entry) if entry.is_dir => entry.path.clone(),
            Some(entry) => entry
                .path
                .parent()
                .map_or_else(|| self.root.clone(), Path::to_path_buf),
            None => self.root.clone(),
        };

        let (is_cut, src) = match clip {
            TreeClipboard::Copy(p) => (false, p),
            TreeClipboard::Cut(p) => (true, p),
        };

        let Ok(src_meta) = fs::symlink_metadata(&src) else {
            let msg = format!("Source no longer exists: {}", src.display());
            self.status_message = Some(msg.clone());
            return FileTreeOutcome::Message(msg);
        };

        if src_meta.is_dir() && is_self_or_descendant(&src, &dest_dir) {
            let msg = "Cannot copy or move a directory into itself or a descendant".to_owned();
            self.status_message = Some(msg.clone());
            return FileTreeOutcome::Message(msg);
        }

        let Some(file_name) = src.file_name() else {
            let msg = "Invalid source path".to_owned();
            self.status_message = Some(msg.clone());
            return FileTreeOutcome::Message(msg);
        };
        let dest = dest_dir.join(file_name);

        if dest.symlink_metadata().is_ok() {
            let msg = format!("Target already exists: {}", dest.display());
            self.status_message = Some(msg.clone());
            return FileTreeOutcome::Message(msg);
        }

        if is_cut {
            for hook in &self.rename_hooks {
                if let Err(reason) = hook.will_rename(&src, &dest) {
                    self.status_message = Some(reason.clone());
                    return FileTreeOutcome::Message(reason);
                }
            }

            if let Err(err) = fs::rename(&src, &dest) {
                if err.kind() == ErrorKind::CrossesDevices {
                    if let Err(copy_err) = copy_entry_safely(&src, &dest, src_meta.is_dir()) {
                        let msg = format!("Move failed: {copy_err}");
                        self.status_message = Some(msg.clone());
                        return FileTreeOutcome::Message(msg);
                    }
                    let rm_res = if src_meta.is_dir() {
                        fs::remove_dir_all(&src)
                    } else {
                        fs::remove_file(&src)
                    };
                    if let Err(rm_err) = rm_res {
                        let msg = format!("Move cleanup failed: {rm_err}");
                        self.status_message = Some(msg.clone());
                        return FileTreeOutcome::Message(msg);
                    }
                } else {
                    let msg = format!("Move failed: {err}");
                    self.status_message = Some(msg.clone());
                    return FileTreeOutcome::Message(msg);
                }
            }

            self.clipboard = None;
            self.remap_tracked_paths(&src, &dest);
            for hook in &self.rename_hooks {
                hook.did_rename(&src, &dest);
            }
            self.expand_ancestors(&dest);
            self.refresh();
            self.select_path(&dest);
            self.status_message = Some(format!("Moved to {}", dest.display()));
            FileTreeOutcome::Renamed {
                old_path: src,
                new_path: dest,
            }
        } else {
            if let Err(err) = copy_entry_safely(&src, &dest, src_meta.is_dir()) {
                let msg = format!("Copy failed: {err}");
                self.status_message = Some(msg.clone());
                return FileTreeOutcome::Message(msg);
            }
            self.expand_ancestors(&dest);
            self.refresh();
            self.select_path(&dest);
            let msg = format!("Copied to {}", dest.display());
            self.status_message = Some(msg.clone());
            FileTreeOutcome::Message(msg)
        }
    }

    fn expand_ancestors(&mut self, path: &Path) {
        let mut cur = path.parent();
        while let Some(dir) = cur {
            if dir == self.root {
                break;
            }
            if !dir.starts_with(&self.root) {
                break;
            }
            self.expanded_dirs.insert(dir.to_path_buf());
            cur = dir.parent();
        }
    }

    fn remap_tracked_paths(&mut self, old_prefix: &Path, new_prefix: &Path) {
        let old_expanded: Vec<PathBuf> = self.expanded_dirs.iter().cloned().collect();
        self.expanded_dirs.clear();
        for p in old_expanded {
            if let Ok(rel) = p.strip_prefix(old_prefix) {
                if rel.as_os_str().is_empty() {
                    self.expanded_dirs.insert(new_prefix.to_path_buf());
                } else {
                    self.expanded_dirs.insert(new_prefix.join(rel));
                }
            } else {
                self.expanded_dirs.insert(p);
            }
        }

        if let Some(clip) = &mut self.clipboard {
            let p = match clip {
                TreeClipboard::Copy(p) | TreeClipboard::Cut(p) => p,
            };
            if let Ok(rel) = p.strip_prefix(old_prefix) {
                *p = if rel.as_os_str().is_empty() {
                    new_prefix.to_path_buf()
                } else {
                    new_prefix.join(rel)
                };
            }
        }
    }

    fn remove_tracked_paths(&mut self, removed: &Path) {
        self.expanded_dirs.retain(|p| !p.starts_with(removed));
        if let Some(clip) = &self.clipboard {
            let p = match clip {
                TreeClipboard::Copy(p) | TreeClipboard::Cut(p) => p,
            };
            if p.starts_with(removed) {
                self.clipboard = None;
            }
        }
    }

    fn highest_priority_badge(&self, path: &Path, is_dir: bool) -> Option<FileBadge> {
        let mut best: Option<FileBadge> = None;
        for provider in &self.badge_providers {
            if let Some(candidate) = provider.badge_for(path, is_dir)
                && best.as_ref().is_none_or(|b| candidate.priority > b.priority)
            {
                best = Some(candidate);
            }
        }
        best
    }

    /// Arrow column + icon (+ trailing space) drawn before an entry's name.
    ///
    /// Files get a blank placeholder as wide as a folder's expand arrow, so file icons
    /// line up with sibling folder icons (like `neo-tree`/`nvim-tree`).
    fn entry_icon(&self, entry: &FileTreeEntry) -> String {
        if self.have_nerd_font {
            if entry.is_dir {
                if entry.expanded {
                    "\u{25BE} \u{e5fe} ".to_owned()
                } else {
                    "\u{25B8} \u{e5ff} ".to_owned()
                }
            } else {
                format!("  {} ", file_icon(&entry.name).0)
            }
        } else if entry.is_dir {
            if entry.expanded {
                "v ".to_owned()
            } else {
                "> ".to_owned()
            }
        } else {
            "  ".to_owned()
        }
    }

    fn box_title(&self) -> String {
        let name = self
            .root
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("File Tree");
        format!("Files: {name}")
    }

    fn has_bottom_bar(&self) -> bool {
        self.prompt.is_some() || !self.filter_query.is_empty()
    }

    fn format_bottom_bar_text(&self) -> String {
        match &self.prompt {
            Some(PromptState::Create { input, .. }) => format!("Create: {input}"),
            Some(PromptState::Rename { input, .. }) => format!("Rename: {input}"),
            Some(PromptState::DeleteConfirm { target, is_dir }) => {
                let name = target
                    .file_name()
                    .map_or_else(|| target.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned());
                let suffix = if *is_dir { "/" } else { "" };
                format!("Trash {name}{suffix}? [y/N]")
            }
            Some(PromptState::Filter { input, .. }) => format!("/{input}"),
            None => {
                if !self.filter_query.is_empty() {
                    format!("Filter: {}", self.filter_query)
                } else {
                    String::new()
                }
            }
        }
    }

    fn active_text_prompt_cursor(&self) -> Option<(usize, &str, usize)> {
        match &self.prompt {
            Some(PromptState::Create { input, cursor, .. }) => Some((8, input.as_str(), *cursor)),
            Some(PromptState::Rename { input, cursor, .. }) => Some((8, input.as_str(), *cursor)),
            Some(PromptState::Filter { input, cursor }) => Some((1, input.as_str(), *cursor)),
            Some(PromptState::DeleteConfirm { .. }) | None => None,
        }
    }
}

struct FloatGeometry {
    row: u16,
    col: u16,
    width: u16,
    height: u16,
}

fn compute_float_geometry(term_cols: u16, term_rows: u16) -> FloatGeometry {
    let scaled_w = u16::try_from(u32::from(term_cols) * 70 / 100).unwrap_or(MAX_RENDER_WIDTH);
    let max_w = MAX_RENDER_WIDTH.min(term_cols);
    let min_w = MIN_RENDER_WIDTH.min(max_w);
    let width = scaled_w.clamp(min_w, max_w);

    let max_h = term_rows.saturating_sub(4).max(4).min(term_rows);
    let min_h = MIN_RENDER_HEIGHT.min(max_h);
    let scaled_h = u16::try_from(u32::from(term_rows) * 75 / 100).unwrap_or(max_h);
    let height = scaled_h.clamp(min_h, max_h);

    let row = term_rows.saturating_sub(height) / 2;
    let col = term_cols.saturating_sub(width) / 2;

    FloatGeometry {
        row,
        col,
        width,
        height,
    }
}

const fn effective_scroll(
    stored_scroll: usize,
    selected: usize,
    total: usize,
    visible_rows: usize,
) -> usize {
    if visible_rows == 0 || total <= visible_rows {
        return 0;
    }
    let max_scroll = total.saturating_sub(visible_rows);
    let mut scroll = if stored_scroll > max_scroll {
        max_scroll
    } else {
        stored_scroll
    };
    if selected < scroll {
        scroll = selected;
    } else if selected >= scroll + visible_rows {
        scroll = selected + 1 - visible_rows;
    }
    scroll
}

#[allow(clippy::too_many_arguments)]
fn write_sanitized_graphemes(
    grid: &mut CellGrid,
    row: u16,
    base_col: u16,
    start_offset: usize,
    max_cols: usize,
    raw: &str,
    fg: Color,
    bg: Color,
    modifiers: CellModifiers,
) -> usize {
    let clean = sanitize_text(raw);
    let mut off = start_offset;
    let mut rest = clean.as_ref();
    while let Some((grapheme, next)) = next_grapheme(rest) {
        rest = next;
        let gw = grapheme_display_width(grapheme, 0, 8);
        if gw == 0 {
            continue;
        }
        if off.saturating_add(gw) > max_cols {
            break;
        }
        let col = base_col.saturating_add(u16::try_from(off).unwrap_or(0));
        if col.saturating_add(u16::try_from(gw).unwrap_or(1)) > grid.width() {
            break;
        }
        grid.set_cell(row, col, grapheme, fg, bg, None, modifiers);
        for k in 1..gw {
            let cont_col = col.saturating_add(u16::try_from(k).unwrap_or(0));
            grid.set_continuation(row, cont_col, fg, bg, None, modifiers);
        }
        off += gw;
    }
    off
}

fn display_width(raw: &str) -> usize {
    let mut total = 0usize;
    let mut rest = raw;
    while let Some((grapheme, next)) = next_grapheme(rest) {
        rest = next;
        total = total.saturating_add(grapheme_display_width(grapheme, 0, 8));
    }
    total
}

fn next_grapheme(s: &str) -> Option<(&str, &str)> {
    let mut chars = s.char_indices();
    let (_, first) = chars.next()?;
    let mut end = first.len_utf8();

    if is_regional_indicator(first) {
        if let Some((idx, ch)) = chars.next()
            && is_regional_indicator(ch)
        {
            end = idx + ch.len_utf8();
        }
        return Some((&s[..end], &s[end..]));
    }

    let mut after_zwj = false;
    for (idx, ch) in chars {
        if ch == '\u{200D}' {
            end = idx + ch.len_utf8();
            after_zwj = true;
            continue;
        }
        if after_zwj {
            end = idx + ch.len_utf8();
            after_zwj = false;
            continue;
        }
        if is_grapheme_extend(ch) {
            end = idx + ch.len_utf8();
            continue;
        }
        break;
    }

    Some((&s[..end], &s[end..]))
}

fn is_regional_indicator(ch: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&ch)
}

fn is_grapheme_extend(ch: char) -> bool {
    char_display_width(ch) == 0
        || matches!(
            ch,
            '\u{FE00}'..='\u{FE0F}'
                | '\u{E0100}'..='\u{E01EF}'
                | '\u{1F3FB}'..='\u{1F3FF}'
                | '\u{20E3}'
        )
}

/// Lifecycle spec for the file tree: loaded on its first `file_tree.*` command.
pub fn plugin_spec(root: PathBuf, float_id: FloatId, have_nerd_font: bool) -> PluginSpec {
    PluginSpec {
        name: PLUGIN_NAME,
        load_on: LoadOn::Lazy,
        events: &[],
        command_prefix: Some("file_tree"),
        factory: Box::new(move || Box::new(FileTree::new(root, float_id, have_nerd_font))),
    }
}

/// Name of the file tree plugin.
pub const PLUGIN_NAME: &str = "file_tree";

impl FileTree {
    /// Turns an action outcome into requests for the host.
    fn request_outcome(&mut self, outcome: FileTreeOutcome, cx: &mut PluginContext<'_>) {
        match outcome {
            FileTreeOutcome::None | FileTreeOutcome::Close => {}
            FileTreeOutcome::OpenFile(path) => {
                self.close();
                cx.request(HostRequest::OpenFile(path));
            }
            FileTreeOutcome::YankPath(path) => {
                cx.request(HostRequest::Message(format!("Yanked {path}")));
                cx.request(HostRequest::Yank(path));
            }
            FileTreeOutcome::Renamed { old_path, new_path } => {
                cx.request(HostRequest::PathRenamed { old_path, new_path });
            }
            FileTreeOutcome::Deleted(path) => {
                cx.request(HostRequest::Message(format!("Trashed {}", path.display())));
                cx.request(HostRequest::PathRemoved(path));
            }
            FileTreeOutcome::Message(msg) => cx.request(HostRequest::Message(msg)),
        }
    }
}

impl Plugin for FileTree {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn handle_command(&mut self, cmd: &CommandId, cx: &mut PluginContext<'_>) -> bool {
        let outcome = Self::handle_command(self, cmd);
        self.request_outcome(outcome, cx);
        true
    }

    fn has_focus(&self) -> bool {
        self.is_open()
    }

    fn handle_key(&mut self, key: KeyPress, cx: &mut PluginContext<'_>) {
        let outcome = if self.is_prompt_active() {
            self.handle_prompt_key(key)
        } else {
            self.handle_popup_key(key, cx.registry)
        };
        self.request_outcome(outcome, cx);
    }

    fn handle_mouse(&mut self, mouse: MouseEvent, cx: &mut PluginContext<'_>) -> bool {
        let (cols, rows) = cx.term_size;
        match Self::handle_mouse(self, mouse, cols, rows) {
            Some(outcome) => {
                self.request_outcome(outcome, cx);
                true
            }
            None => false,
        }
    }

    fn render(&self, grid: &mut CellGrid, theme: &UiTheme) {
        if self.is_open() {
            self.render_into_grid(grid, theme);
        }
    }
}

/// Nerd Font glyph and color kind for a file named `name` (special names first, then extension).
#[must_use]
pub fn file_icon(name: &str) -> (&'static str, FileIconKind) {
    const RUST: &str = "\u{e7a8}";
    const TOML: &str = "\u{e6b2}";
    let lower = name.to_ascii_lowercase();
    let special = match lower.as_str() {
        "cargo.toml" | "rust-toolchain" | "rust-toolchain.toml" => Some((RUST, FileIconKind::Rust)),
        "cargo.lock" => Some(("\u{f023}", FileIconKind::Lock)),
        ".gitignore" | ".gitattributes" | ".gitmodules" | ".gitkeep" => {
            Some(("\u{f1d3}", FileIconKind::Git))
        }
        "license" | "license.md" | "license.txt" | "license-mit" | "license-apache" | "copying" => {
            Some(("\u{e60a}", FileIconKind::License))
        }
        "makefile" | "justfile" | "dockerfile" | ".editorconfig" | ".env" => {
            Some(("\u{e615}", FileIconKind::Config))
        }
        _ => None,
    };
    if let Some(icon) = special {
        return icon;
    }
    let ext = lower.rsplit_once('.').map_or("", |(stem, ext)| if stem.is_empty() { "" } else { ext });
    match ext {
        "rs" => (RUST, FileIconKind::Rust),
        "toml" => (TOML, FileIconKind::Config),
        "yaml" | "yml" | "ini" | "conf" | "cfg" => ("\u{e615}", FileIconKind::Config),
        "md" | "markdown" | "mdx" | "rst" => ("\u{e73e}", FileIconKind::Markdown),
        "json" | "jsonc" | "json5" => ("\u{e60b}", FileIconKind::Json),
        "lock" => ("\u{f023}", FileIconKind::Lock),
        "sh" | "bash" | "zsh" | "fish" => ("\u{e795}", FileIconKind::Shell),
        "py" | "pyi" => ("\u{e606}", FileIconKind::Python),
        "lua" => ("\u{e620}", FileIconKind::Lua),
        "js" | "mjs" | "cjs" | "jsx" => ("\u{e74e}", FileIconKind::JavaScript),
        "ts" | "mts" | "cts" | "tsx" => ("\u{e628}", FileIconKind::TypeScript),
        "html" | "htm" => ("\u{e736}", FileIconKind::Html),
        "css" | "scss" | "sass" => ("\u{e749}", FileIconKind::Css),
        "c" | "h" => ("\u{e61e}", FileIconKind::C),
        "cpp" | "cc" | "cxx" | "hpp" | "hh" => ("\u{e61d}", FileIconKind::C),
        "go" => ("\u{e627}", FileIconKind::Go),
        "nix" => ("\u{f313}", FileIconKind::Nix),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "ico" | "bmp" => {
            ("\u{f1c5}", FileIconKind::Image)
        }
        "txt" | "log" => ("\u{f15c}", FileIconKind::Text),
        _ => ("\u{f15b}", FileIconKind::Default),
    }
}

const fn badge_color(kind: FileBadgeKind, theme: &UiTheme) -> Color {
    match kind {
        FileBadgeKind::DiagError | FileBadgeKind::GitConflict => theme.undercurl_error,
        FileBadgeKind::DiagWarn | FileBadgeKind::GitModified => theme.undercurl_warn,
        FileBadgeKind::DiagInfo | FileBadgeKind::GitUntracked => theme.undercurl_info,
        FileBadgeKind::DiagHint | FileBadgeKind::GitStaged => theme.undercurl_hint,
        FileBadgeKind::GitIgnored => theme.gutter_fg,
        FileBadgeKind::Custom => theme.float_title_fg,
    }
}

const fn is_cancel_key(key: KeyPress) -> bool {
    matches!(key.code, KeyCode::Esc)
        || (matches!(key.code, KeyCode::Char('c')) && key.modifiers.ctrl)
}

fn apply_text_edit_key(input: &mut String, cursor: &mut usize, key: KeyPress) -> bool {
    *cursor = (*cursor).min(input.len());
    while *cursor > 0 && !input.is_char_boundary(*cursor) {
        *cursor -= 1;
    }

    match key.code {
        KeyCode::Backspace => {
            if *cursor == 0 {
                return false;
            }
            let prev = prev_char_boundary(input, *cursor);
            input.drain(prev..*cursor);
            *cursor = prev;
            true
        }
        KeyCode::Delete => {
            if *cursor >= input.len() {
                return false;
            }
            let next = next_char_boundary(input, *cursor);
            input.drain(*cursor..next);
            true
        }
        KeyCode::Left => {
            *cursor = prev_char_boundary(input, *cursor);
            false
        }
        KeyCode::Right => {
            *cursor = next_char_boundary(input, *cursor);
            false
        }
        KeyCode::Home => {
            *cursor = 0;
            false
        }
        KeyCode::End => {
            *cursor = input.len();
            false
        }
        KeyCode::Char('u') if key.modifiers.ctrl => {
            if input.is_empty() {
                return false;
            }
            input.clear();
            *cursor = 0;
            true
        }
        KeyCode::Char(ch) if !key.modifiers.ctrl && !key.modifiers.alt && !ch.is_control() => {
            input.insert(*cursor, ch);
            *cursor += ch.len_utf8();
            true
        }
        _ => false,
    }
}

fn prev_char_boundary(s: &str, idx: usize) -> usize {
    if idx == 0 {
        return 0;
    }
    let mut p = idx - 1;
    while p > 0 && !s.is_char_boundary(p) {
        p -= 1;
    }
    p
}

fn next_char_boundary(s: &str, idx: usize) -> usize {
    if idx >= s.len() {
        return s.len();
    }
    let mut n = idx + 1;
    while n < s.len() && !s.is_char_boundary(n) {
        n += 1;
    }
    n
}

fn validate_relative_create_path(raw: &str) -> Result<PathBuf, String> {
    if raw.is_empty() {
        return Err("Path cannot be empty".to_owned());
    }
    if raw.contains('\0') {
        return Err("Path cannot contain NUL bytes".to_owned());
    }
    if raw.starts_with('/')
        || raw.starts_with('\\')
        || Path::new(raw)
            .components()
            .any(|c| matches!(c, Component::Prefix(_) | Component::RootDir))
    {
        return Err("Absolute paths are not allowed".to_owned());
    }
    let normalized = raw.replace('\\', "/");
    let mut out = PathBuf::new();
    for part in normalized.split('/') {
        if part.is_empty() || part == "." {
            return Err("Invalid empty or '.' path segment".to_owned());
        }
        if part == ".." {
            return Err("Path traversal ('..') is not allowed".to_owned());
        }
        out.push(part);
    }
    if out.as_os_str().is_empty() {
        return Err("Path cannot be empty".to_owned());
    }
    // Double-check with std::path::Path components (catches Windows drive prefixes).
    for comp in out.components() {
        if !matches!(comp, Component::Normal(_)) {
            return Err("Invalid path component".to_owned());
        }
    }
    Ok(out)
}

fn validate_single_filename(name: &str) -> Result<(), String> {
    if name.is_empty() || name == "." || name == ".." {
        return Err("Invalid file name".to_owned());
    }
    if name.contains('\0') || name.contains('/') || name.contains('\\') {
        return Err("Rename target must be a valid single file name".to_owned());
    }
    Ok(())
}

fn is_self_or_descendant(src_dir: &Path, dest_dir: &Path) -> bool {
    if dest_dir == src_dir || dest_dir.starts_with(src_dir) {
        return true;
    }
    if let (Ok(canon_src), Ok(canon_dest)) = (fs::canonicalize(src_dir), fs::canonicalize(dest_dir))
        && (canon_dest == canon_src || canon_dest.starts_with(&canon_src))
    {
        return true;
    }
    let norm_src = lexical_normalize(src_dir);
    let norm_dest = lexical_normalize(dest_dir);
    norm_dest == norm_src || norm_dest.starts_with(&norm_src)
}

fn lexical_normalize(path: &Path) -> PathBuf {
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

fn copy_entry_safely(src: &Path, dest: &Path, is_dir: bool) -> std::io::Result<()> {
    if !is_dir {
        fs::copy(src, dest)?;
        return Ok(());
    }

    fs::create_dir_all(dest)?;
    for entry_res in fs::read_dir(src)? {
        let entry = entry_res?;
        let child_src = entry.path();
        let child_meta = fs::symlink_metadata(&child_src)?;
        if child_meta.file_type().is_symlink() {
            continue;
        }
        let child_dest = dest.join(entry.file_name());
        if child_meta.is_dir() {
            copy_entry_safely(&child_src, &child_dest, true)?;
        } else if child_meta.is_file() {
            fs::copy(&child_src, &child_dest)?;
        }
    }
    Ok(())
}
