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
//! `<leader>s.` lists the recently used files, given by the host
//! ([`Picker::open_recent`]).
//!
//! `<leader><leader>` lists the open files, given by the host
//! ([`Picker::open_files`]); `<C-x>` closes one.
//!
//! `<leader>hp` lists what waits for the user in the plugins' chats
//! ([`crate::external_plugins::PendingItem`]); `<CR>` goes there.
//!
//! Keys: type to filter, `<C-n>`/`<C-p>` or `<Down>`/`<Up>` to move, `<CR>` to
//! open, `<C-t>` to reveal the file in the file tree, `<C-u>` clears the query,
//! `<C-w>` deletes a word, `<Esc>`/`<C-c>` closes.

use std::any::Any;
use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
#[cfg(test)]
use std::time::Duration;

use ruvi_core::list_scroll::{default_scrolloff, list_scroll};
use ruvi_modal::{KeyCode, KeyPress};
#[cfg(test)]
use ruvi_tui::ui::{CellGrid, UiTheme};

use self::files::FilesSource;
use self::grep::GrepSource;
pub(crate) use self::open::OpenEntry;
use self::open::OpenSource;
use self::pending::PendingSource;
use self::recent::RecentSource;
use self::source::PickerSource;
use self::worker::{PickerWorker, WorkerResult};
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

struct CachedIndex {
    index: Arc<FileIndex>,
    stale: bool,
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
    /// Dedicated lazily spawned worker for file scans and live grep.
    worker: PickerWorker,
    /// Latest completed [`FileIndex`] per root, reused across open/close cycles.
    index_cache: HashMap<PathBuf, CachedIndex>,
    /// Root currently being scanned on the worker, if any.
    scanning_root: Option<PathBuf>,
    /// Generation of the latest submitted scan job.
    active_scan_gen: u64,
}

impl Picker {
    /// Creates a closed picker for the project at `root`.
    #[must_use]
    pub fn new(root: PathBuf, have_nerd_font: bool, hooks: Hooks) -> Self {
        Self {
            source: None,
            tab_root: TabRootFollower::new(root.clone()),
            root,
            have_nerd_font,
            query: String::new(),
            selected: 0,
            scroll: Cell::new(0),
            scrolloff: default_scrolloff(),
            worker: PickerWorker::new(hooks),
            index_cache: HashMap::new(),
            scanning_root: None,
            active_scan_gen: 0,
        }
    }

    /// `true` while the picker is showing.
    #[must_use]
    pub fn is_open(&self) -> bool {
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

    /// Mutable access to the open source, when it is an `S`.
    fn source_as_mut<S: PickerSource>(&mut self) -> Option<&mut S> {
        let source: &mut dyn Any = self.source.as_deref_mut()?;
        source.downcast_mut()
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
        self.selected = 0;
        self.scroll.set(0);
    }

    /// Returns the cached index for `self.root` (if any) and starts a background
    /// scan when uncached or marked stale.
    fn prepare_index(&mut self) -> (Option<Arc<FileIndex>>, bool) {
        let (cached, needs_scan) = match self.index_cache.get(&self.root) {
            Some(entry) => (Some(Arc::clone(&entry.index)), entry.stale),
            None => (None, true),
        };
        if needs_scan && self.scanning_root.as_ref() != Some(&self.root) {
            self.active_scan_gen = self.worker.submit_scan(self.root.clone());
            self.scanning_root = Some(self.root.clone());
        }
        let scanning = needs_scan || self.scanning_root.as_ref() == Some(&self.root);
        (cached, scanning)
    }

    /// Shows the file picker immediately, scanning the project in the background if needed.
    pub fn open(&mut self) {
        self.poll();
        let (index, scanning) = self.prepare_index();
        self.show(FilesSource::new(index, scanning, self.have_nerd_font));
    }

    /// Shows live text search immediately, scanning the project in the background if needed.
    pub fn open_grep(&mut self) {
        self.poll();
        let (index, scanning) = self.prepare_index();
        self.show(GrepSource::new(index, scanning, self.have_nerd_font));
    }

    /// Shows the picker over what waits for the user.
    pub(crate) fn open_pending(&mut self, items: Vec<PendingItem>) {
        self.worker.cancel_grep();
        self.show(PendingSource::new(items));
        self.refilter();
    }

    /// Switches to the active tab's root, as a command does.
    pub(crate) fn follow_tab_root(&mut self, tab_root: Option<&Path>) {
        if let Some(root) = self.tab_root.follow(tab_root) {
            self.root = root;
        }
    }

    /// Shows the picker over the recently used files.
    pub(crate) fn open_recent(&mut self, files: Vec<PathBuf>) {
        self.worker.cancel_grep();
        self.show(RecentSource::new(files, &self.root, self.have_nerd_font));
        self.refilter();
    }

    /// Shows the picker over the open files, the one used last first.
    pub(crate) fn open_files(&mut self, entries: Vec<OpenEntry>) {
        self.worker.cancel_grep();
        self.show(OpenSource::new(entries, &self.root, self.have_nerd_font));
        self.refilter();
    }

    /// Lists `entries` instead, keeping the text typed and the row. Does
    /// nothing unless the open files are listed.
    pub(crate) fn refresh_open_files(&mut self, entries: Vec<OpenEntry>) {
        if self.source_as::<OpenSource>().is_none() {
            return;
        }
        let (selected, scroll) = (self.selected, self.scroll.get());
        self.source = Some(Box::new(OpenSource::new(
            entries,
            &self.root,
            self.have_nerd_font,
        )));
        self.refilter();
        self.selected = selected.min(self.len().saturating_sub(1));
        self.scroll.set(scroll);
    }

    /// Hides the picker and cancels any in-flight scan or grep while keeping completed caches.
    pub fn close(&mut self) {
        self.source = None;
        self.worker.cancel_grep();
        if self.scanning_root.take().is_some() {
            self.worker.cancel_scan();
        }
    }

    /// Marks any cached index covering `path` as stale so the next open refreshes it.
    pub fn invalidate_path(&mut self, path: &Path) {
        let mut matched = false;
        for (root, entry) in &mut self.index_cache {
            if path.starts_with(root) {
                entry.stale = true;
                matched = true;
            }
        }
        if !matched {
            self.invalidate_all();
        }
    }

    /// Marks every cached root index as stale so the next open refreshes it.
    pub fn invalidate_all(&mut self) {
        for entry in self.index_cache.values_mut() {
            entry.stale = true;
        }
    }

    /// Drains completed background scan and grep jobs; returns `true` if UI state changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        for result in self.worker.take_results() {
            match result {
                WorkerResult::Scanned {
                    root,
                    index,
                    generation,
                } => {
                    self.index_cache.insert(
                        root.clone(),
                        CachedIndex {
                            index: Arc::clone(&index),
                            stale: false,
                        },
                    );
                    if self.scanning_root.as_ref() == Some(&root)
                        && generation == self.active_scan_gen
                    {
                        self.scanning_root = None;
                    }
                    if root == self.root {
                        changed |= self.apply_scanned_index(index);
                    }
                }
                WorkerResult::Grepped {
                    needle,
                    results,
                    generation,
                } => {
                    if let Some(grep) = self.source_as_mut::<GrepSource>()
                        && grep.apply_results(needle, results, generation)
                    {
                        self.selected = 0;
                        self.scroll.set(0);
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    fn apply_scanned_index(&mut self, index: Arc<FileIndex>) -> bool {
        let query = self.query.clone();
        if let Some(files) = self.source_as_mut::<FilesSource>() {
            files.set_index(index, &query);
            self.selected = 0;
            self.scroll.set(0);
            return true;
        }
        if let Some(grep) = self.source_as_mut::<GrepSource>() {
            grep.set_index(index, &query);
            self.dispatch_pending_grep(true);
            return true;
        }
        false
    }

    fn dispatch_pending_grep(&mut self, immediate: bool) {
        let (pending, cancel) = {
            let Some(grep) = self.source_as_mut::<GrepSource>() else {
                return;
            };
            (grep.take_pending_search(), grep.take_needs_cancel())
        };
        if let Some(req) = pending {
            let generation = self
                .worker
                .submit_grep(req.index, req.needle, req.only, immediate);
            if let Some(grep) = self.source_as_mut::<GrepSource>() {
                grep.set_active_generation(generation);
            }
        } else if cancel {
            self.worker.cancel_grep();
            if let Some(grep) = self.source_as_mut::<GrepSource>() {
                grep.set_active_generation(0);
            }
        }
    }

    fn refilter(&mut self) {
        self.poll();
        if let Some(source) = self.source.as_mut() {
            source.filter(&self.query);
        }
        self.dispatch_pending_grep(false);
        self.selected = 0;
        self.scroll.set(0);
    }

    /// Deterministically drains all in-flight background scans and grep jobs.
    #[cfg(test)]
    pub(crate) fn wait_for_idle(&mut self) {
        loop {
            self.worker.wait_idle();
            let changed = self.poll();
            if self.worker.is_idle() && !changed {
                return;
            }
        }
    }

    #[cfg(test)]
    pub(crate) const fn worker_started(&self) -> bool {
        self.worker.is_started()
    }

    /// Configures grep debounce duration in tests.
    #[cfg(test)]
    pub(crate) fn set_grep_debounce(&self, debounce: Duration) {
        self.worker.set_grep_debounce(debounce);
    }

    /// Pauses or resumes the background worker in tests to inspect loading states.
    #[cfg(test)]
    pub(crate) fn set_worker_paused(&self, paused: bool) {
        self.worker.set_paused(paused);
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
        self.poll();
        let ctrl = key.modifiers.ctrl;
        match key.code {
            KeyCode::Esc => self.close(),
            KeyCode::Char('c') if ctrl => self.close(),
            KeyCode::Enter => {
                let request = self.source.as_ref().and_then(|s| s.accept(self.selected));
                self.finish(request, cx);
            }
            KeyCode::Char('t') if ctrl => {
                let path = self.source.as_ref().and_then(|s| s.reveal(self.selected));
                self.finish(path.map(HostRequest::RevealInTree), cx);
            }
            KeyCode::Char('x') if ctrl => {
                let source = self.source.as_ref();
                if let Some(request) = source.and_then(|s| s.close_item(self.selected)) {
                    cx.request(request);
                }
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

#[path = "picker_worker.rs"]
mod worker;

#[path = "picker_files.rs"]
mod files;

#[path = "picker_grep.rs"]
mod grep;

#[path = "picker_pending.rs"]
mod pending;

#[path = "picker_open.rs"]
mod open;

#[path = "picker_recent.rs"]
mod recent;

#[cfg(test)]
#[path = "picker_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "picker_pending_tests.rs"]
mod pending_tests;

#[cfg(test)]
#[path = "picker_worker_tests.rs"]
mod worker_tests;
