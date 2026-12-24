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
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
#[cfg(test)]
use std::time::Duration;

use ruvi_core::list_scroll::{default_scrolloff, list_scroll};
use ruvi_modal::{KeyCode, KeyPress};
#[cfg(test)]
use ruvi_tui::ui::{CellGrid, UiTheme};

use self::files::FilesSource;
use self::grep::GrepSource;
use self::pending::PendingSource;
use self::source::PickerSource;
#[cfg(test)]
use self::worker::GREP_DEBOUNCE;
use self::worker::{PickerWorker, ScanKind};
use crate::external_plugins::PendingItem;
use crate::file_index::FileIndex;
use crate::plugin::TabRootFollower;
use crate::plugin::{HostRequest, LoadOn, PluginContext, PluginSpec};

pub use self::worker::Hooks;

/// Name of the plugin.
pub const PLUGIN_NAME: &str = "picker";
/// Command that opens the file picker.
pub const FILES_COMMAND: &str = "picker.files";
/// Command that opens the live text search.
pub const GREP_COMMAND: &str = "picker.grep";

/// Lifecycle spec: loaded on the first `picker.*` command.
#[must_use]
pub fn plugin_spec(root: PathBuf, have_nerd_font: bool, hooks: Hooks) -> PluginSpec {
    PluginSpec {
        name: PLUGIN_NAME,
        load_on: LoadOn::Lazy,
        events: &[],
        command_prefix: Some("picker"),
        factory: Box::new(move || Box::new(Picker::new(root, have_nerd_font, hooks))),
    }
}

/// The built-in search float.
pub struct Picker {
    /// What is being searched; `None` while the picker is closed.
    source: RefCell<Option<Box<dyn PickerSource>>>,
    /// Lazily spawned background worker for directory scans and live grep.
    worker: RefCell<Option<PickerWorker>>,
    hooks: Hooks,
    root: PathBuf,
    /// Switches `root` to the active tab's root.
    tab_root: TabRootFollower,
    have_nerd_font: bool,
    query: String,
    selected: Cell<usize>,
    /// First visible row, kept by each draw so the view stays put while the
    /// selection moves inside it.
    scroll: Cell<usize>,
    /// The editor's `scrolloff`, kept around the selection.
    scrolloff: usize,
    /// Generation of the active picker open/close session.
    session_gen: Cell<u64>,
    /// Generation of the active grep query within the session.
    query_gen: Cell<u64>,
    #[cfg(test)]
    grep_debounce: Cell<Duration>,
}

impl Picker {
    /// Creates a closed picker for the project at `root`.
    #[must_use]
    pub fn new(root: PathBuf, have_nerd_font: bool, hooks: Hooks) -> Self {
        Self {
            source: RefCell::new(None),
            worker: RefCell::new(None),
            hooks,
            tab_root: TabRootFollower::new(root.clone()),
            root,
            have_nerd_font,
            query: String::new(),
            selected: Cell::new(0),
            scroll: Cell::new(0),
            scrolloff: default_scrolloff(),
            session_gen: Cell::new(0),
            query_gen: Cell::new(0),
            #[cfg(test)]
            grep_debounce: Cell::new(GREP_DEBOUNCE),
        }
    }

    /// `true` while the picker is showing.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.source.borrow().is_some()
    }

    /// The text typed so far.
    #[must_use]
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Relative paths of the current matches, best first.
    #[must_use]
    pub fn visible_files(&self) -> Vec<String> {
        self.sync_worker();
        let source = self.source.borrow();
        let Some(any) = source.as_deref().map(|s| s as &dyn Any) else {
            return Vec::new();
        };
        any.downcast_ref::<FilesSource>()
            .map(FilesSource::visible)
            .unwrap_or_default()
    }

    /// `true` when showing the live text search.
    #[must_use]
    pub fn is_grep(&self) -> bool {
        let source = self.source.borrow();
        let Some(any) = source.as_deref().map(|s| s as &dyn Any) else {
            return false;
        };
        any.downcast_ref::<GrepSource>().is_some()
    }

    /// Matching lines of the text search as `(path, 1-based line)`, in order.
    #[must_use]
    pub fn grep_lines(&self) -> Vec<(String, usize)> {
        self.sync_worker();
        let source = self.source.borrow();
        let Some(any) = source.as_deref().map(|s| s as &dyn Any) else {
            return Vec::new();
        };
        any.downcast_ref::<GrepSource>()
            .map(GrepSource::lines)
            .unwrap_or_default()
    }

    /// Number of rows in the list.
    fn len(&self) -> usize {
        self.source.borrow().as_ref().map_or(0, |s| s.len())
    }

    /// Index of the highlighted match.
    #[must_use]
    pub fn selected(&self) -> usize {
        self.sync_worker();
        self.selected.get()
    }

    /// Shows the picker over `source`, with an empty query.
    fn show(&mut self, source: impl PickerSource) {
        self.source.replace(Some(Box::new(source)));
        self.query.clear();
        self.selected.set(0);
        self.scroll.set(0);
    }

    /// Opens the file picker immediately and scans the project in the background.
    pub fn open(&mut self) {
        self.ensure_worker();
        let mut files = FilesSource::new_pending(self.have_nerd_font);
        let worker = self.worker.borrow();
        if let Some(worker) = worker.as_ref() {
            let session = worker.start_session();
            self.session_gen.set(session);
            worker.enqueue_scan(session, ScanKind::Files, self.root.clone());
        } else {
            let index = std::sync::Arc::new(FileIndex::scan(&self.root, false));
            files.set_index(index, "");
        }
        drop(worker);
        self.show(files);
    }

    /// Opens live grep immediately and scans the project in the background.
    pub fn open_grep(&mut self) {
        self.ensure_worker();
        let mut grep = GrepSource::new_pending(self.have_nerd_font);
        let worker = self.worker.borrow();
        if let Some(worker) = worker.as_ref() {
            let session = worker.start_session();
            self.session_gen.set(session);
            worker.enqueue_scan(session, ScanKind::Grep, self.root.clone());
        } else {
            let index = std::sync::Arc::new(FileIndex::scan(&self.root, false));
            grep.set_index(index);
        }
        drop(worker);
        self.show(grep);
    }

    /// Shows the picker over what waits for the user.
    pub(crate) fn open_pending(&mut self, items: Vec<PendingItem>) {
        if let Some(worker) = self.worker.borrow().as_ref() {
            worker.cancel_session();
        }
        self.show(PendingSource::new(items));
        self.refilter();
    }

    /// Hides the picker, cancels any active scan or search, and frees its items.
    pub fn close(&mut self) {
        if let Some(worker) = self.worker.borrow().as_ref() {
            worker.cancel_session();
        }
        self.source.replace(None);
        self.selected.set(0);
        self.scroll.set(0);
    }

    fn refilter(&mut self) {
        self.sync_worker();
        if let Some(source) = self.source.borrow_mut().as_deref_mut() {
            let any: &mut dyn Any = source;
            if let Some(grep) = any.downcast_mut::<GrepSource>() {
                self.dispatch_grep(grep, false);
            } else {
                source.filter(&self.query);
            }
        }
        self.selected.set(0);
        self.scroll.set(0);
    }

    fn move_selection(&mut self, delta: isize) {
        self.sync_worker();
        let len = self.len();
        if len == 0 {
            return;
        }
        let next = self
            .selected
            .get()
            .saturating_add_signed(delta)
            .min(len - 1);
        self.selected.set(next);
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
        self.sync_worker();
        let ctrl = key.modifiers.ctrl;
        match key.code {
            KeyCode::Esc => self.close(),
            KeyCode::Char('c') if ctrl => self.close(),
            KeyCode::Enter => {
                let request = self
                    .source
                    .borrow()
                    .as_ref()
                    .and_then(|s| s.accept(self.selected.get()));
                self.finish(request, cx);
            }
            KeyCode::Char('t') if ctrl => {
                let path = self
                    .source
                    .borrow()
                    .as_ref()
                    .and_then(|s| s.reveal(self.selected.get()));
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
    fn scroll_for(&self, rows: usize, total: usize) -> usize {
        let stored = self.scroll.get();
        let scroll = list_scroll(stored, self.selected.get(), total, rows, self.scrolloff);
        self.scroll.set(scroll);
        scroll
    }

    /// Deterministically drains all in-flight background scans and grep jobs.
    #[cfg(test)]
    pub(crate) fn wait_for_worker(&self) {
        loop {
            {
                let worker = self.worker.borrow();
                if let Some(worker) = worker.as_ref() {
                    worker.wait_idle();
                } else {
                    break;
                }
            }
            self.sync_worker();
            let idle = self
                .worker
                .borrow()
                .as_ref()
                .is_none_or(PickerWorker::is_idle);
            if idle {
                break;
            }
        }
    }

    /// Configures grep debounce duration in tests.
    #[cfg(test)]
    pub(crate) fn set_grep_debounce(&self, debounce: Duration) {
        self.grep_debounce.set(debounce);
        if let Some(worker) = self.worker.borrow().as_ref() {
            worker.set_grep_debounce(debounce);
        }
    }

    /// Pauses or resumes the background worker in tests to inspect loading states.
    #[cfg(test)]
    pub(crate) fn set_worker_paused(&self, paused: bool) {
        self.ensure_worker();
        if let Some(worker) = self.worker.borrow().as_ref() {
            worker.set_paused(paused);
        }
    }
}

#[path = "picker_plugin.rs"]
mod plugin;

#[path = "picker_draw.rs"]
mod draw;

#[path = "picker_source.rs"]
mod source;

#[path = "picker_worker.rs"]
mod worker;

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

#[cfg(test)]
#[path = "picker_worker_tests.rs"]
mod worker_tests;
