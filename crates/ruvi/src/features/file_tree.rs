//! Floating rounded file tree explorer (`T2.6`).
//!
//! Provides a synchronous, cross-platform floating file explorer (`\`) with:
//! - Extensible [`TrashBackend`] seam for safe trash deletion
//! - Scoped [`KeyScope::Popup`] keymap resolution isolated from [`ruvi_modal::ModalEngine`]
//! - Safe filesystem CRUD (`a` create, `r` rename, `d` trash delete, `c`/`x`/`p` copy/cut/paste,
//!   `y` yank path, `H` toggle dotfiles, `/` incremental filter, `R` refresh)
//! - Rounded floating window rendering into [`CellGrid`] with C0/C1/BiDi sanitization

use std::cell::Cell;
use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use crate::plugin::{EventKind, LoadOn, PluginContext, PluginSpec};
use ruvi_core::display_map::{char_display_width, grapheme_display_width};
use ruvi_core::editor::FloatId;
use ruvi_core::list_scroll::{default_scrolloff, editor_scrolloff, list_scroll};
use ruvi_core::overlays::ContextMenu;
use ruvi_modal::keymap_spec::DefaultBinding;
use ruvi_modal::{Action, CommandId, KeyCode, KeyPress, KeyResolution, KeyScope, KeymapRegistry};
/// Re-exported: the statusline uses the same file icons.
pub use ruvi_tui::ui::file_icon;
use ruvi_tui::ui::responsive::wrap_text;
use ruvi_tui::ui::{
    CellGrid, CellModifiers, Color, MouseButton, MouseEvent, MouseKind, sanitize_text,
};

#[path = "file_tree_found.rs"]
mod found;
#[path = "file_tree_hints.rs"]
mod hints;
#[path = "file_tree_input.rs"]
mod input;
#[path = "file_tree_layout.rs"]
mod layout;
#[path = "file_tree_marks.rs"]
mod marks;
#[path = "file_tree_menu.rs"]
mod menu;
#[path = "file_tree_plugin.rs"]
mod plugin;
#[path = "file_tree_preview.rs"]
pub mod preview;
#[path = "file_tree_render.rs"]
mod render;
#[path = "file_tree_sidebar.rs"]
pub mod sidebar;
pub use found::Lister;
pub use marks::Wake;

/// Entries moved per mouse wheel notch inside the tree.
const MOUSE_WHEEL_ENTRIES: usize = 3;

/// Abstraction over OS trash deletion so unit tests can inject deterministic mocks.
pub trait TrashBackend: Send + Sync {
    /// Moves `path` to the OS trash/recycle bin.
    fn trash(&self, path: &Path) -> Result<(), String>;
}

/// Default [`TrashBackend`]: the user's own trash ([`ruvi_core::trash`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct OsTrashBackend;

impl TrashBackend for OsTrashBackend {
    fn trash(&self, path: &Path) -> Result<(), String> {
        ruvi_core::trash::move_to_trash(path).map_err(|err| err.to_string())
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
    /// User asked for the `:` command line.
    CommandLine,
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
        error: Option<String>,
    },
    Rename {
        target: PathBuf,
        input: String,
        cursor: usize,
        error: Option<String>,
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

/// Name of the file tree popup context in `[keymaps.file_tree]`.
pub const CONTEXT: &str = "file_tree";

const fn row(
    context: &'static str,
    keys: &'static str,
    action: &'static str,
    desc: &'static str,
) -> DefaultBinding {
    DefaultBinding {
        context,
        keys,
        action,
        desc,
    }
}

const TREE_OPEN: &str = "Open file or toggle folder";
const TREE_PARENT: &str = "Collapse folder or go to parent";
const TREE_CLOSE: &str = "Close file tree";
const TREE_LEAVE: &str = "Go from the sidebar to the code";
const TREE_COMMAND: &str = "Open the command line";
const TREE_DOWN: &str = "Move down";
const TREE_UP: &str = "Move up";

/// Default key that opens the tree, in every buffer.
pub(crate) const KEYS_GLOBAL: &[DefaultBinding] = &[row(
    "normal",
    "<Bslash>",
    "file_tree.toggle",
    "Toggle file tree",
)];

/// Default keys while the file tree has focus.
pub(crate) const KEYS_POPUP: &[DefaultBinding] = &[
    row(CONTEXT, "<Bslash>", "file_tree.close", TREE_CLOSE),
    row(CONTEXT, "q", "file_tree.close", TREE_CLOSE),
    row(CONTEXT, "<C-Right>", "file_tree.leave", TREE_LEAVE),
    row(CONTEXT, "<C-w>l", "file_tree.leave", TREE_LEAVE),
    row(CONTEXT, "<C-w>w", "file_tree.leave", TREE_LEAVE),
    row(CONTEXT, ":", "file_tree.command_line", TREE_COMMAND),
    row(
        CONTEXT,
        "<Esc>",
        "file_tree.dismiss",
        "Clear filter, then leave the sidebar or close",
    ),
    row(CONTEXT, "j", "file_tree.down", TREE_DOWN),
    row(CONTEXT, "<Down>", "file_tree.down", TREE_DOWN),
    row(CONTEXT, "k", "file_tree.up", TREE_UP),
    row(CONTEXT, "<Up>", "file_tree.up", TREE_UP),
    row(CONTEXT, "gg", "file_tree.top", "Jump to top"),
    row(CONTEXT, "G", "file_tree.bottom", "Jump to bottom"),
    row(CONTEXT, "<CR>", "file_tree.activate", TREE_OPEN),
    row(CONTEXT, "l", "file_tree.activate", TREE_OPEN),
    row(CONTEXT, "o", "file_tree.activate", TREE_OPEN),
    row(CONTEXT, "h", "file_tree.collapse_or_parent", TREE_PARENT),
    row(CONTEXT, "<BS>", "file_tree.collapse_or_parent", TREE_PARENT),
    row(CONTEXT, "a", "file_tree.create", "Create file or directory"),
    row(CONTEXT, "r", "file_tree.rename", "Rename entry"),
    row(CONTEXT, "d", "file_tree.delete", "Move entry to trash"),
    row(CONTEXT, "c", "file_tree.copy", "Copy entry"),
    row(CONTEXT, "x", "file_tree.cut", "Cut entry"),
    row(CONTEXT, "p", "file_tree.paste", "Paste entry"),
    row(CONTEXT, "y", "file_tree.yank_path", "Yank entry path"),
    row(
        CONTEXT,
        "H",
        "file_tree.toggle_hidden",
        "Toggle hidden dotfiles",
    ),
    row(CONTEXT, "/", "file_tree.filter", "Filter entries"),
    row(CONTEXT, "R", "file_tree.refresh", "Refresh file tree"),
    row(CONTEXT, "m", "file_tree.menu", "Open context menu"),
];

/// Floating rounded directory explorer overlay (`\`).
pub struct FileTree {
    root: PathBuf,
    /// Switches `root` to the active tab's root.
    tab_root: crate::plugin::TabRootFollower,
    float_id: FloatId,
    have_nerd_font: bool,
    open: bool,
    show_hidden: bool,
    filter_query: String,
    entries: Vec<FileTreeEntry>,
    expanded_dirs: BTreeSet<PathBuf>,
    selected: usize,
    scroll_offset: usize,
    /// The editor's `scrolloff`, kept around the selection.
    scrolloff: usize,
    /// Set by a click so the list never jumps under the pointer; keys clear it.
    pinned: bool,
    pending_keys: Vec<KeyPress>,
    prompt: Option<PromptState>,
    clipboard: Option<TreeClipboard>,
    status_message: Option<String>,
    status_is_error: bool,
    /// The menu of a right click or keyboard menu trigger on an entry.
    menu: Option<ContextMenu>,
    /// Multi-key prefix buffered while the context menu is open.
    menu_pending: String,
    /// Last known terminal size `(cols, rows)` for menu placement and clamping.
    last_term_size: Cell<(u16, u16)>,
    trash_backend: Box<dyn TrashBackend>,
    /// The Git mark of each file shown.
    marks: marks::Marks,
    /// The browsing keys written at the foot.
    hints: hints::Hints,
    /// Entries shown before the filter narrowed them.
    unfiltered: usize,
    /// The tree as a sidebar (`file_tree_layout`).
    side: sidebar::Side,
    /// The files of closed folders, for the filter.
    search: found::Search,
    /// The selected file's text (`file_tree_layout = "preview"`).
    preview: preview::Preview,
}

impl FileTree {
    /// Creates a new closed [`FileTree`] rooted at `root` bound to `float_id`.
    #[must_use]
    pub fn new(root: PathBuf, float_id: FloatId, have_nerd_font: bool) -> Self {
        Self {
            tab_root: crate::plugin::TabRootFollower::new(root.clone()),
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
            scrolloff: default_scrolloff(),
            pinned: false,
            pending_keys: Vec::new(),
            prompt: None,
            clipboard: None,
            status_message: None,
            status_is_error: false,
            menu: None,
            menu_pending: String::new(),
            last_term_size: Cell::new((80, 24)),
            trash_backend: Box::new(OsTrashBackend),
            marks: marks::Marks::default(),
            hints: hints::default_hints(),
            unfiltered: 0,
            side: sidebar::Side::default(),
            search: found::Search::default(),
            preview: preview::Preview::default(),
        }
    }

    /// Shows Git marks, and calls `wake` when new ones are ready.
    pub fn set_wake(&mut self, wake: Wake) {
        self.marks.set_wake(wake);
    }

    /// Lets the filter search closed folders, with `lister` run on a thread
    /// that calls `wake` when it is done.
    pub fn set_search(&mut self, lister: Lister, wake: Wake) {
        self.search.set_host(lister, wake);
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
        self.side.focused = true;
        self.pending_keys.clear();
        self.prompt = None;
        self.clear_status();
        self.refresh();
    }

    /// Opens the tree with `path` selected, expanding its parent folders.
    /// Does nothing for a path outside the tree's root.
    pub fn reveal(&mut self, path: &Path) {
        if !path.starts_with(&self.root) {
            return;
        }
        self.open(None);
        self.filter_query.clear();
        self.expand_ancestors(path);
        self.refresh();
        self.select_path(path);
    }

    /// Closes the file tree overlay and clears transient prompt/pending state.
    pub fn close(&mut self) {
        self.open = false;
        self.pending_keys.clear();
        self.prompt = None;
        self.clear_status();
        self.menu = None;
        self.menu_pending.clear();
        self.preview.clear();
    }

    /// Toggles the file tree open or closed.
    pub fn toggle(&mut self, root: Option<PathBuf>) {
        if self.open && !self.side.has_keys() {
            self.focus();
        } else if self.open {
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

    /// Re-roots the tree when the active tab's root changed, and says whether
    /// it did.
    pub fn follow_tab_root(&mut self, tab_root: Option<&Path>) -> bool {
        let Some(root) = self.tab_root.follow(tab_root) else {
            return false;
        };
        self.set_root_internal(root);
        if self.open {
            self.refresh();
        }
        true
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
                KeyCode::Char('y' | 'Y') if key.modifiers.is_empty() => {
                    let target_path = target.clone();
                    self.execute_delete(target_path)
                }
                KeyCode::Char('n' | 'N' | 'q') | KeyCode::Esc | KeyCode::Enter => {
                    self.set_notice("Delete cancelled".to_owned());
                    FileTreeOutcome::None
                }
                KeyCode::Char('c') if key.modifiers.ctrl => {
                    self.set_notice("Delete cancelled".to_owned());
                    FileTreeOutcome::None
                }
                _ => {
                    self.prompt = Some(prompt);
                    FileTreeOutcome::None
                }
            },
            PromptState::Create { .. } | PromptState::Rename { .. } => {
                self.handle_path_prompt_key(prompt, key)
            }
            PromptState::Filter { input, cursor } => {
                if is_cancel_key(key) {
                    self.filter_query.clear();
                    self.refresh();
                    return FileTreeOutcome::None;
                }
                if key.code == KeyCode::Enter && key.modifiers.is_empty() {
                    self.filter_query.clone_from(input);
                    self.refresh();
                    return FileTreeOutcome::None;
                }
                if key.modifiers.ctrl && matches!(key.code, KeyCode::Char('n' | 'p')) {
                    self.selected = if key.code == KeyCode::Char('n') {
                        (self.selected + 1).min(self.entries.len().saturating_sub(1))
                    } else {
                        self.selected.saturating_sub(1)
                    };
                } else if apply_text_edit_key(input, cursor, key) {
                    self.filter_query.clone_from(input);
                    self.refresh();
                    self.select_first_direct_match();
                }
                self.prompt = Some(prompt);
                FileTreeOutcome::None
            }
        }
    }

    fn handle_path_prompt_key(
        &mut self,
        mut prompt: PromptState,
        key: KeyPress,
    ) -> FileTreeOutcome {
        let (is_create, path, input, cursor, error) = match &mut prompt {
            PromptState::Create {
                base_dir,
                input,
                cursor,
                error,
            } => (true, base_dir.clone(), input, cursor, error),
            PromptState::Rename {
                target,
                input,
                cursor,
                error,
            } => (false, target.clone(), input, cursor, error),
            _ => return FileTreeOutcome::None,
        };
        if is_cancel_key(key) {
            if error.is_some() {
                self.clear_status();
            }
            return FileTreeOutcome::None;
        }
        if key.code == KeyCode::Enter && key.modifiers.is_empty() {
            let raw = input.clone();
            let res = if is_create {
                self.execute_create(&path, &raw)
            } else {
                self.execute_rename(path, &raw)
            };
            return match res {
                Ok(outcome) => outcome,
                Err(msg) => {
                    *error = Some(msg.clone());
                    let outcome = self.set_error(msg);
                    self.prompt = Some(prompt);
                    outcome
                }
            };
        }
        if apply_text_edit_key(input, cursor, key) {
            *error = None;
            self.clear_status();
        }
        self.prompt = Some(prompt);
        FileTreeOutcome::None
    }

    /// Resolves `key` exclusively against `KeyScope::Popup(self.float_id)` in `registry`
    /// (preserving local `gg` pending state) without touching `ModalEngine`.
    pub fn handle_popup_key(
        &mut self,
        key: KeyPress,
        registry: &KeymapRegistry,
    ) -> FileTreeOutcome {
        if self.is_prompt_active() {
            return self.handle_prompt_key(key);
        }
        if self.menu.is_some() {
            return self.menu_key(key, registry);
        }

        let key = key.normalized();
        let scopes = [KeyScope::Popup(self.float_id)];

        if self.pending_keys.is_empty() {
            match registry.resolve(&scopes, &[key]) {
                KeyResolution::Exact(Action::Custom(cmd)) => {
                    if cmd.as_str() == "file_tree.menu" {
                        self.open_menu_at_selected(registry)
                    } else {
                        self.handle_command(&cmd)
                    }
                }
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
                    if cmd.as_str() == "file_tree.menu" {
                        self.open_menu_at_selected(registry)
                    } else {
                        self.handle_command(&cmd)
                    }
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
    #[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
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
            "file_tree.dismiss" => {
                if !self.filter_query.is_empty() {
                    self.filter_query.clear();
                    self.refresh();
                    FileTreeOutcome::None
                } else if self.status_message.is_some() {
                    self.clear_status();
                    FileTreeOutcome::None
                } else if self.side.is_docked() {
                    self.leave();
                    FileTreeOutcome::None
                } else {
                    self.close();
                    FileTreeOutcome::Close
                }
            }
            "file_tree.leave" => {
                if self.side.is_docked() {
                    self.leave();
                }
                FileTreeOutcome::None
            }
            "file_tree.command_line" => FileTreeOutcome::CommandLine,
            "file_tree.down" => {
                self.clear_status();
                if !self.entries.is_empty() && self.selected + 1 < self.entries.len() {
                    self.selected += 1;
                }
                FileTreeOutcome::None
            }
            "file_tree.up" => {
                self.clear_status();
                self.selected = self.selected.saturating_sub(1);
                FileTreeOutcome::None
            }
            "file_tree.top" => {
                self.clear_status();
                self.selected = 0;
                FileTreeOutcome::None
            }
            "file_tree.bottom" => {
                self.clear_status();
                self.selected = self.entries.len().saturating_sub(1);
                FileTreeOutcome::None
            }
            "file_tree.activate" => {
                self.clear_status();
                self.activate_selected()
            }
            "file_tree.collapse_or_parent" => {
                self.clear_status();
                self.collapse_or_parent();
                FileTreeOutcome::None
            }
            "file_tree.create" => {
                self.clear_status();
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
                    error: None,
                });
                FileTreeOutcome::None
            }
            "file_tree.rename" => {
                if let Some((target, input)) = self
                    .entries
                    .get(self.selected)
                    .map(|e| (e.path.clone(), e.name.clone()))
                {
                    self.clear_status();
                    let cursor = input.len();
                    self.pending_keys.clear();
                    self.prompt = Some(PromptState::Rename {
                        target,
                        input,
                        cursor,
                        error: None,
                    });
                }
                FileTreeOutcome::None
            }
            "file_tree.delete" => {
                if let Some((target, is_dir)) = self
                    .entries
                    .get(self.selected)
                    .map(|e| (e.path.clone(), e.is_dir))
                {
                    self.clear_status();
                    self.pending_keys.clear();
                    self.prompt = Some(PromptState::DeleteConfirm { target, is_dir });
                }
                FileTreeOutcome::None
            }
            "file_tree.copy" => {
                if let Some(entry) = self.entries.get(self.selected) {
                    self.clipboard = Some(TreeClipboard::Copy(entry.path.clone()));
                    let msg = format!("Copy: {}", entry.name);
                    self.set_notice(msg.clone());
                    FileTreeOutcome::Message(msg)
                } else {
                    FileTreeOutcome::None
                }
            }
            "file_tree.cut" => {
                if let Some(entry) = self.entries.get(self.selected) {
                    self.clipboard = Some(TreeClipboard::Cut(entry.path.clone()));
                    let msg = format!("Cut: {}", entry.name);
                    self.set_notice(msg.clone());
                    FileTreeOutcome::Message(msg)
                } else {
                    FileTreeOutcome::None
                }
            }
            "file_tree.paste" => self.execute_paste(),
            "file_tree.yank_path" => {
                if let Some(entry) = self.entries.get(self.selected) {
                    let path_str = entry.path.to_string_lossy().into_owned();
                    self.set_notice(format!("Yanked {path_str}"));
                    FileTreeOutcome::YankPath(path_str)
                } else {
                    FileTreeOutcome::None
                }
            }
            "file_tree.toggle_hidden" => {
                self.clear_status();
                self.show_hidden = !self.show_hidden;
                self.refresh();
                FileTreeOutcome::None
            }
            "file_tree.filter" => {
                self.clear_status();
                let input = self.filter_query.clone();
                let cursor = input.len();
                self.pending_keys.clear();
                self.prompt = Some(PromptState::Filter { input, cursor });
                self.search.list(&self.root, self.show_hidden);
                FileTreeOutcome::None
            }
            "file_tree.refresh" => {
                self.clear_status();
                if !self.filter_query.is_empty() {
                    self.search.list(&self.root, self.show_hidden);
                }
                self.reread();
                FileTreeOutcome::None
            }
            _ => FileTreeOutcome::None,
        }
    }

    /// Handles a mouse event while the tree is open, using the same geometry as
    /// [`Self::render_into_grid`] for a `term_cols` x `term_rows` screen.
    ///
    /// - Left click on an entry selects it and activates it (open file / toggle folder).
    /// - Right click on an entry selects it and opens the menu of its actions.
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
        self.handle_mouse_with_registry(mouse, term_cols, term_rows, None)
    }

    /// Handles a mouse event using live key hints from `registry` when opening
    /// the context menu.
    pub fn handle_mouse_with_registry(
        &mut self,
        mouse: MouseEvent,
        term_cols: u16,
        term_rows: u16,
        registry: Option<&KeymapRegistry>,
    ) -> Option<FileTreeOutcome> {
        self.last_term_size.set((term_cols, term_rows));
        if !self.open || self.is_prompt_active() || term_cols < 4 || term_rows < 4 {
            return None;
        }
        self.dismiss_unrenderable_menu((term_cols, term_rows));
        if self.menu.is_some() && mouse.kind != MouseKind::Down(MouseButton::Right) {
            return self.menu_mouse(mouse, (term_cols, term_rows));
        }
        self.menu = None;
        self.menu_pending.clear();
        let area = self.layout(term_cols, term_rows).area;
        let inside = mouse.column >= area.col
            && mouse.column < area.col.saturating_add(area.width)
            && mouse.row >= area.row
            && mouse.row < area.row.saturating_add(area.height);

        match mouse.kind {
            MouseKind::Down(MouseButton::Left) if !inside && !self.side.is_docked() => {
                self.close();
                Some(FileTreeOutcome::Close)
            }
            MouseKind::Down(MouseButton::Left) => {
                let idx = self.entry_at(mouse.column, mouse.row, term_cols, term_rows)?;
                self.clear_status();
                self.pending_keys.clear();
                self.selected = idx;
                Some(self.activate_selected())
            }
            MouseKind::Down(MouseButton::Right) => {
                let idx = self.entry_at(mouse.column, mouse.row, term_cols, term_rows)?;
                self.pending_keys.clear();
                self.selected = idx;
                self.clear_status();
                Some(self.open_menu((mouse.row, mouse.column), (term_cols, term_rows), registry))
            }
            MouseKind::ScrollDown | MouseKind::ScrollUp if inside => {
                // Over the file's text, the wheel moves the text.
                let lines = MOUSE_WHEEL_ENTRIES.cast_signed();
                let lines = if mouse.kind == MouseKind::ScrollDown {
                    lines
                } else {
                    -lines
                };
                if self.preview.wheel(mouse, lines) {
                    return Some(FileTreeOutcome::None);
                }
                if self.entries.is_empty() {
                    return None;
                }
                self.clear_status();
                let before = self.selected;
                self.selected = if matches!(mouse.kind, MouseKind::ScrollDown) {
                    (self.selected + MOUSE_WHEEL_ENTRIES).min(self.entries.len() - 1)
                } else {
                    self.selected.saturating_sub(MOUSE_WHEEL_ENTRIES)
                };
                let list_rows = self.list_rows(term_cols, term_rows);
                self.pinned = false;
                self.scroll_offset = self.scroll_for(list_rows);
                (self.selected != before).then_some(FileTreeOutcome::None)
            }
            _ => None,
        }
    }

    /// Number of entry rows the box shows on a `term_cols` x `term_rows` screen.
    fn list_rows(&self, term_cols: u16, term_rows: u16) -> usize {
        usize::from(self.layout(term_cols, term_rows).list.height)
    }

    /// First visible entry when the list shows `list_rows` entries.
    fn scroll_for(&self, list_rows: usize) -> usize {
        let margin = if self.pinned { 0 } else { self.scrolloff };
        list_scroll(
            self.scroll_offset,
            self.selected,
            self.entries.len(),
            list_rows,
            margin,
        )
    }

    /// Follows the editor's `scrolloff` and keeps the stored scroll in step
    /// with the selection, so the view stays put while the selection moves.
    fn sync_scroll(&mut self, cx: &PluginContext<'_>) {
        self.scrolloff = editor_scrolloff(cx.editor);
        self.pinned = false;
        self.scroll_offset = self.scroll_for(self.list_rows(cx.term_size.0, cx.term_size.1));
    }

    /// Maps a screen cell to the index of the entry drawn there, if any. Also pins the
    /// current scroll so selecting a visible entry never makes the list jump.
    fn entry_at(&mut self, col: u16, row: u16, term_cols: u16, term_rows: u16) -> Option<usize> {
        let layout = self.layout(term_cols, term_rows);
        let (area, list) = (layout.row, layout.list);
        if col < area.col || col >= area.col.saturating_add(area.width) || row < list.row {
            return None;
        }
        let list_rows = usize::from(list.height);
        let rel = usize::from(row - list.row);
        if rel >= list_rows {
            return None;
        }
        let scroll = self.scroll_for(list_rows);
        let idx = scroll + rel;
        if idx >= self.entries.len() {
            return None;
        }
        self.scroll_offset = scroll;
        self.pinned = true;
        Some(idx)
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

    /// Reads the open folders and the marks again, since files may have changed.
    pub fn reread(&mut self) {
        self.marks.forget();
        self.refresh();
    }

    /// Reads the open folders again.
    pub fn refresh(&mut self) {
        let prev_selected = self.entries.get(self.selected).map(|e| e.path.clone());
        let mut rebuilt = Vec::new();
        let mut visited = BTreeSet::new();
        if let Ok(canon) = fs::canonicalize(&self.root) {
            visited.insert(canon);
        }

        let query_lower = self.filter_query.to_lowercase();
        self.collect_dir_entries(&self.root, 0, &query_lower, &mut visited, &mut rebuilt);
        self.entries = rebuilt;
        if query_lower.is_empty() {
            self.unfiltered = self.entries.len();
        } else {
            self.search.list_once(&self.root, self.show_hidden);
            self.add_found(&query_lower);
        }
        let files = self.entries.iter().filter(|e| !e.is_dir);
        let files = files.map(|e| e.path.clone()).collect();
        // While the filter is typed, what was read is still good.
        self.marks
            .request(&self.root, files, self.filter_query.is_empty());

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

        items.sort_by(|(_, name_a, dir_a), (_, name_b, dir_b)| {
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
                let can_descend = canon_opt.as_ref().is_none_or(|c| visited.insert(c.clone()));
                if can_descend {
                    child_matched = self.collect_dir_entries(
                        &path,
                        depth + 1,
                        query_lower,
                        visited,
                        &mut children,
                    );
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
            // In what the filter found, a folder is opened for good.
            if !self.filter_query.is_empty() {
                self.filter_query.clear();
                self.expand_ancestors(&entry.path);
                self.expanded_dirs.insert(entry.path.clone());
            } else if self.expanded_dirs.contains(&entry.path) {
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
        if entry.is_dir && entry.expanded && self.filter_query.is_empty() {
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

    fn execute_create(
        &mut self,
        base_dir: &Path,
        raw_input: &str,
    ) -> Result<FileTreeOutcome, String> {
        let trimmed = raw_input.trim();
        let is_dir = trimmed.ends_with('/') || trimmed.ends_with('\\');
        let rel_path = validate_relative_create_path(trimmed.trim_end_matches(['/', '\\']))?;
        let target = base_dir.join(&rel_path);
        if target.symlink_metadata().is_ok() {
            return Err(format!("Target already exists: {}", target.display()));
        }

        if is_dir {
            fs::create_dir_all(&target).map_err(|err| format!("Create dir failed: {err}"))?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)
                    .map_err(|err| format!("Create parent dirs failed: {err}"))?;
            }
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)
                .map_err(|err| format!("Create file failed: {err}"))?;
        }

        self.expand_ancestors(&target);
        self.refresh();
        self.select_path(&target);
        let msg = format!("Created {}", target.display());
        self.set_notice(msg.clone());
        Ok(FileTreeOutcome::Message(msg))
    }

    fn execute_rename(
        &mut self,
        old_path: PathBuf,
        raw_name: &str,
    ) -> Result<FileTreeOutcome, String> {
        let new_name = raw_name.trim();
        validate_single_filename(new_name)?;

        let parent = old_path.parent().unwrap_or(&self.root);
        let new_path = parent.join(new_name);
        if new_path == old_path {
            return Ok(FileTreeOutcome::None);
        }
        if new_path.symlink_metadata().is_ok() {
            return Err(format!("Target already exists: {}", new_path.display()));
        }
        fs::rename(&old_path, &new_path).map_err(|err| format!("Rename failed: {err}"))?;

        self.remap_tracked_paths(&old_path, &new_path);
        self.refresh();
        self.select_path(&new_path);
        self.set_notice(format!("Renamed to {new_name}"));
        Ok(FileTreeOutcome::Renamed { old_path, new_path })
    }

    fn execute_delete(&mut self, target: PathBuf) -> FileTreeOutcome {
        match self.trash_backend.trash(&target) {
            Ok(()) => {
                self.remove_tracked_paths(&target);
                self.refresh();
                self.set_notice(format!("Trashed {}", target.display()));
                FileTreeOutcome::Deleted(target)
            }
            Err(err) => self.set_error(format!("Trash failed: {err}")),
        }
    }

    fn execute_paste(&mut self) -> FileTreeOutcome {
        let Some(clip) = self.clipboard.clone() else {
            return self.set_error("Clipboard is empty".to_owned());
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
            return self.set_error(format!("Source no longer exists: {}", src.display()));
        };
        if src_meta.is_dir() && is_self_or_descendant(&src, &dest_dir) {
            return self.set_error(
                "Cannot copy or move a directory into itself or a descendant".to_owned(),
            );
        }
        let Some(file_name) = src.file_name() else {
            return self.set_error("Invalid source path".to_owned());
        };
        let dest = dest_dir.join(file_name);
        if dest.symlink_metadata().is_ok() {
            return self.set_error(format!("Target already exists: {}", dest.display()));
        }

        if is_cut {
            if let Err(err) = fs::rename(&src, &dest) {
                if err.kind() == ErrorKind::CrossesDevices {
                    if let Err(copy_err) = copy_entry_safely(&src, &dest, src_meta.is_dir()) {
                        return self.set_error(format!("Move failed: {copy_err}"));
                    }
                    let rm_res = if src_meta.is_dir() {
                        fs::remove_dir_all(&src)
                    } else {
                        fs::remove_file(&src)
                    };
                    if let Err(rm_err) = rm_res {
                        return self.set_error(format!("Move cleanup failed: {rm_err}"));
                    }
                } else {
                    return self.set_error(format!("Move failed: {err}"));
                }
            }
            self.clipboard = None;
            self.remap_tracked_paths(&src, &dest);
            self.expand_ancestors(&dest);
            self.refresh();
            self.select_path(&dest);
            self.set_notice(format!("Moved to {}", dest.display()));
            FileTreeOutcome::Renamed {
                old_path: src,
                new_path: dest,
            }
        } else {
            if let Err(err) = copy_entry_safely(&src, &dest, src_meta.is_dir()) {
                return self.set_error(format!("Copy failed: {err}"));
            }
            self.expand_ancestors(&dest);
            self.refresh();
            self.select_path(&dest);
            let msg = format!("Copied to {}", dest.display());
            self.set_notice(msg.clone());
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

    /// Icon (+ blanks) drawn before an entry's name: two after a Nerd Font
    /// icon, which many terminals draw wider than its cell. Without a Nerd
    /// Font an arrow stands for a folder, and files are indented as much.
    fn entry_icon(&self, entry: &FileTreeEntry) -> String {
        match (self.have_nerd_font, entry.is_dir, entry.expanded) {
            (true, true, true) => "\u{e5fe}  ".to_owned(),
            (true, true, false) => "\u{e5ff}  ".to_owned(),
            (true, false, _) => format!("{}  ", file_icon(&entry.name).0),
            (false, true, true) => "v ".to_owned(),
            (false, true, false) => "> ".to_owned(),
            (false, false, _) => "  ".to_owned(),
        }
    }

    fn box_title(&self) -> String {
        self.root
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("File Tree")
            .to_owned()
    }

    /// Whether the filter field is shown: only once it is asked for.
    fn shows_filter(&self) -> bool {
        matches!(self.prompt, Some(PromptState::Filter { .. })) || !self.filter_query.is_empty()
    }

    fn clear_status(&mut self) {
        self.status_message = None;
        self.status_is_error = false;
    }

    fn set_notice(&mut self, msg: String) {
        self.status_message = Some(msg);
        self.status_is_error = false;
    }

    fn set_error(&mut self, msg: String) -> FileTreeOutcome {
        self.status_message = Some(msg.clone());
        self.status_is_error = true;
        FileTreeOutcome::Message(msg)
    }

    fn prompt_error(&self) -> Option<&str> {
        match &self.prompt {
            Some(PromptState::Create { error, .. } | PromptState::Rename { error, .. }) => {
                error.as_deref()
            }
            _ => None,
        }
    }

    fn empty_state_message(&self) -> String {
        if self.filter_query.is_empty() {
            "Empty directory".to_owned()
        } else if self.search.is_listing() {
            "Searching\u{2026}".to_owned()
        } else {
            format!("No matches for \"{}\"", sanitize_text(&self.filter_query))
        }
    }

    /// How much the filter found, out of how much it searched.
    fn filter_count(&self) -> String {
        // With the list of files, only files count: it holds no folders.
        let listed = self.search.files(&self.root).map(<[String]>::len);
        let found = self
            .entries
            .iter()
            .filter(|e| e.direct_match && (listed.is_none() || !e.is_dir))
            .count();
        let total = listed.unwrap_or(self.unfiltered);
        let more = if found >= found::MOST_FOUND { "+" } else { "" };
        let listing = if self.search.is_listing() {
            "\u{2026}"
        } else {
            ""
        };
        format!("{found}{more} of {total}{listing}")
    }

    /// Rows under the entries, `width` columns wide: a prompt or a message,
    /// and its error.
    fn note_rows(&self, width: u16) -> u16 {
        let rows = match &self.prompt {
            Some(PromptState::Filter { .. }) => 0,
            Some(_) if self.prompt_error().is_some() => 2,
            Some(PromptState::DeleteConfirm { .. }) => self.note_lines(width).len(),
            Some(_) => 1,
            None if self.status_message.is_some() => self.note_lines(width).len(),
            None => 0,
        };
        u16::try_from(rows).unwrap_or(u16::MAX)
    }

    /// The message, wrapped: a name about to be trashed is never cut off.
    fn note_lines(&self, width: u16) -> Vec<String> {
        wrap_text(&sanitize_text(&self.note_text()), usize::from(width.max(1)))
    }

    fn note_text(&self) -> String {
        match &self.prompt {
            Some(PromptState::DeleteConfirm { target, is_dir }) => {
                let name = target.file_name().map_or_else(
                    || target.to_string_lossy().into_owned(),
                    |n| n.to_string_lossy().into_owned(),
                );
                let suffix = if *is_dir { "/" } else { "" };
                format!("Trash {name}{suffix}? [y/N]")
            }
            _ => self.status_message.clone().unwrap_or_default(),
        }
    }

    fn path_prompt(&self) -> Option<(&'static str, &str, usize)> {
        match &self.prompt {
            Some(PromptState::Create { input, cursor, .. }) => {
                Some(("Create: ", input.as_str(), *cursor))
            }
            Some(PromptState::Rename { input, cursor, .. }) => {
                Some(("Rename: ", input.as_str(), *cursor))
            }
            _ => None,
        }
    }

    fn filter_prompt(&self) -> Option<(&'static str, &str, usize)> {
        match &self.prompt {
            Some(PromptState::Filter { input, cursor }) => Some(("", input.as_str(), *cursor)),
            _ => None,
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "grid writer takes explicit coordinates, column budget, text, and cell styling"
)]
pub(crate) fn write_sanitized_graphemes(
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

pub(crate) fn display_width(raw: &str) -> usize {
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
#[must_use]
pub fn plugin_spec(
    root: PathBuf,
    float_id: FloatId,
    have_nerd_font: bool,
    wake: Wake,
    lister: Lister,
    pane: Box<dyn preview::Pane>,
) -> PluginSpec {
    PluginSpec {
        name: PLUGIN_NAME,
        load_on: LoadOn::Lazy,
        events: &[EventKind::BufWritePost],
        command_prefix: Some("file_tree"),
        factory: Box::new(move || {
            let mut tree = FileTree::new(root, float_id, have_nerd_font);
            tree.set_search(lister, Arc::clone(&wake));
            tree.set_wake(wake);
            tree.set_pane(pane);
            Box::new(tree)
        }),
    }
}

/// Name of the file tree plugin.
pub const PLUGIN_NAME: &str = "file_tree";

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
    let norm_src = ruvi_core::path_util::lexical_normalize(src_dir);
    let norm_dest = ruvi_core::path_util::lexical_normalize(dest_dir);
    norm_dest == norm_src || norm_dest.starts_with(&norm_src)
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

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::is_self_or_descendant;

    #[test]
    fn is_self_or_descendant_clamps_root_parent_traversal() {
        assert!(is_self_or_descendant(
            Path::new("/nonexistent_ruvi_src"),
            Path::new("/../nonexistent_ruvi_src/child"),
        ));
        assert!(is_self_or_descendant(
            Path::new("/nonexistent_ruvi_src/../.."),
            Path::new("/nonexistent_ruvi_other"),
        ));
        assert!(is_self_or_descendant(
            Path::new("/.."),
            Path::new("/nonexistent_ruvi_other"),
        ));
        assert!(!is_self_or_descendant(
            Path::new("/../nonexistent_ruvi_a"),
            Path::new("/../nonexistent_ruvi_b"),
        ));
    }
}
