//! The picker: one search float for every list to choose from, and the file
//! picker (`<leader>sf`), after snacks.nvim's `files` picker.
//!
//! [`Picker`] owns the query, the selection, the scroll and the keys. Each use
//! is a `PickerSource` that supplies its items and what `<CR>` does.
//!
//! A rounded float with an input line and a fuzzy-ranked list of the project's
//! files. The file index (ignore rules, hidden files) and the ranking come from
//! [`crate::file_index`], which the file tree shares. The index is scanned when
//! the picker opens, never at startup.
//!
//! `<leader>sg` opens the same float as a live text search over the project
//! ([`crate::grep`]): every keystroke searches the files for the typed text and
//! `<CR>` jumps to the line.
//!
//! `<leader>hp` lists what waits for the user in the plugins' chats
//! ([`crate::external_plugins::PendingItem`]); `<CR>` goes there.
//!
//! Keys: type to filter, `<C-n>`/`<C-p>` or `<Down>`/`<Up>` to move, `<CR>` to
//! open, `<C-t>` to reveal the file in the file tree, `<C-u>` clears the query,
//! `<C-w>` deletes a word, `<Esc>`/`<C-c>` closes.

use std::any::Any;
use std::cell::Cell;
use std::path::PathBuf;

use ruvi_core::list_scroll::{default_scrolloff, list_scroll};
use ruvi_modal::{KeyCode, KeyPress};
#[cfg(test)]
use ruvi_tui::ui::{CellGrid, UiTheme};

use self::files::FilesSource;
use self::grep::GrepSource;
use self::pending::PendingSource;
use self::source::PickerSource;
use crate::external_plugins::PendingItem;
use crate::plugin::TabRootFollower;
use crate::plugin::{HostRequest, LoadOn, PluginContext, PluginSpec};

/// Name of the plugin.
pub const PLUGIN_NAME: &str = "picker";
/// Command that opens the file picker.
pub const FILES_COMMAND: &str = "picker.files";
/// Command that opens the live text search.
pub const GREP_COMMAND: &str = "picker.grep";

/// Lifecycle spec: loaded on the first `picker.*` command.
#[must_use]
pub fn plugin_spec(root: PathBuf, have_nerd_font: bool) -> PluginSpec {
    PluginSpec {
        name: PLUGIN_NAME,
        load_on: LoadOn::Lazy,
        events: &[],
        command_prefix: Some("picker"),
        factory: Box::new(move || Box::new(Picker::new(root, have_nerd_font))),
    }
}

/// The built-in search float.
pub struct Picker {
    /// What is being searched; `None` while the picker is closed.
    source: Option<Box<dyn PickerSource>>,
    root: PathBuf,
    /// Switches `root` to the active tab's root.
    tab_root: TabRootFollower,
    have_nerd_font: bool,
    query: String,
    selected: usize,
    /// First visible row, kept by each draw so the view stays put while the
    /// selection moves inside it.
    scroll: Cell<usize>,
    /// The editor's `scrolloff`, kept around the selection.
    scrolloff: usize,
}

impl Picker {
    /// Creates a closed picker for the project at `root`.
    #[must_use]
    pub fn new(root: PathBuf, have_nerd_font: bool) -> Self {
        Self {
            source: None,
            tab_root: TabRootFollower::new(root.clone()),
            root,
            have_nerd_font,
            query: String::new(),
            selected: 0,
            scroll: Cell::new(0),
            scrolloff: default_scrolloff(),
        }
    }

    /// `true` while the picker is showing.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.source.is_some()
    }

    /// The text typed so far.
    #[must_use]
    pub fn query(&self) -> &str {
        &self.query
    }

    /// The open source, when it is an `S`.
    fn source_as<S: PickerSource>(&self) -> Option<&S> {
        let source: &dyn Any = self.source.as_deref()?;
        source.downcast_ref()
    }

    /// Relative paths of the current matches, best first.
    #[must_use]
    pub fn visible_files(&self) -> Vec<&str> {
        self.source_as::<FilesSource>()
            .map(FilesSource::visible)
            .unwrap_or_default()
    }

    /// `true` when showing the live text search.
    #[must_use]
    pub fn is_grep(&self) -> bool {
        self.source_as::<GrepSource>().is_some()
    }

    /// Matching lines of the text search as `(path, 1-based line)`, in order.
    #[must_use]
    pub fn grep_lines(&self) -> Vec<(&str, usize)> {
        self.source_as::<GrepSource>()
            .map(GrepSource::lines)
            .unwrap_or_default()
    }

    /// Number of rows in the list.
    fn len(&self) -> usize {
        self.source.as_ref().map_or(0, |s| s.len())
    }

    /// Index of the highlighted match.
    #[must_use]
    pub const fn selected(&self) -> usize {
        self.selected
    }

    /// Shows the picker over `source`, with an empty query.
    fn show(&mut self, source: impl PickerSource) {
        self.source = Some(Box::new(source));
        self.query.clear();
        self.refilter();
    }

    /// Scans the project and shows the picker with an empty query.
    pub fn open(&mut self) {
        self.show(FilesSource::new(&self.root, self.have_nerd_font));
    }

    /// Scans the project and shows the live text search with an empty query.
    pub fn open_grep(&mut self) {
        self.show(GrepSource::new(&self.root, self.have_nerd_font));
    }

    /// Shows the picker over what waits for the user.
    pub(crate) fn open_pending(&mut self, items: Vec<PendingItem>) {
        self.show(PendingSource::new(items));
    }

    /// Hides the picker and frees its items.
    pub fn close(&mut self) {
        self.source = None;
    }

    fn refilter(&mut self) {
        if let Some(source) = self.source.as_mut() {
            source.filter(&self.query);
        }
        self.selected = 0;
        self.scroll.set(0);
    }

    fn move_selection(&mut self, delta: isize) {
        let len = self.len();
        if len == 0 {
            return;
        }
        self.selected = self.selected.saturating_add_signed(delta).min(len - 1);
    }

    /// Closes and asks the host for `request`; stays open when there is none.
    fn finish(&mut self, request: Option<HostRequest>, cx: &mut PluginContext<'_>) {
        if let Some(request) = request {
            self.close();
            cx.request(request);
        }
    }

    fn delete_word(&mut self) {
        let trimmed = self.query.trim_end().len();
        self.query.truncate(trimmed);
        let cut = self.query.rfind(' ').map_or(0, |i| i + 1);
        self.query.truncate(cut);
    }

    fn handle_key_inner(&mut self, key: KeyPress, cx: &mut PluginContext<'_>) {
        let ctrl = key.modifiers.ctrl;
        match key.code {
            KeyCode::Esc => self.close(),
            KeyCode::Char('c') if ctrl => self.close(),
            KeyCode::Enter => {
                let source = self.source.as_ref();
                let request = source.and_then(|s| s.accept(self.selected));
                self.finish(request, cx);
            }
            KeyCode::Char('t') if ctrl => {
                let source = self.source.as_ref();
                let path = source.and_then(|s| s.reveal(self.selected));
                self.finish(path.map(HostRequest::RevealInTree), cx);
            }
            KeyCode::Down => self.move_selection(1),
            KeyCode::Up => self.move_selection(-1),
            KeyCode::Char('n' | 'j') if ctrl => self.move_selection(1),
            KeyCode::Char('p' | 'k') if ctrl => self.move_selection(-1),
            KeyCode::Backspace => {
                if self.query.pop().is_some() {
                    self.refilter();
                }
            }
            KeyCode::Char('u') if ctrl => {
                if !self.query.is_empty() {
                    self.query.clear();
                    self.refilter();
                }
            }
            KeyCode::Char('w') if ctrl => {
                let before = self.query.len();
                self.delete_word();
                if self.query.len() != before {
                    self.refilter();
                }
            }
            KeyCode::Char(ch) if !ctrl && !key.modifiers.alt && !ch.is_control() => {
                self.query.push(ch);
                self.refilter();
            }
            _ => {}
        }
    }

    /// First visible row of a list showing `rows` rows; remembered for the next draw.
    fn scroll_for(&self, rows: usize) -> usize {
        let (stored, total) = (self.scroll.get(), self.len());
        let scroll = list_scroll(stored, self.selected, total, rows, self.scrolloff);
        self.scroll.set(scroll);
        scroll
    }
}

#[path = "picker_plugin.rs"]
mod plugin;

#[path = "picker_draw.rs"]
mod draw;

#[path = "picker_source.rs"]
mod source;

#[path = "picker_files.rs"]
mod files;

#[path = "picker_grep.rs"]
mod grep;

#[path = "picker_pending.rs"]
mod pending;

#[cfg(test)]
#[path = "picker_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "picker_pending_tests.rs"]
mod pending_tests;
