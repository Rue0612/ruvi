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
//! `<leader><leader>` lists the open tabs, given by the host
//! ([`Picker::open_tabs`]). It opens ready to choose; `/` searches.
//!
//! `<leader>sd` lists the problems of the open files, `<leader>/` the lines of
//! the active buffer, `<leader>sn` the files of
//! Ruvi's config folder, `<leader>sw` searches the word under the cursor, and
//! `<leader>sh`, `<leader>sk` and `<leader>sc` list the help tags, the keys and the commands,
//! all given by the host.
//!
//! `<leader>hp` lists what waits for the user in the plugins' chats
//! ([`crate::external_plugins::PendingItem`]); `<CR>` goes there.
//!
//! `<leader>sr` opens the last search again.
//!
//! `picker_layout` shows the text of the selected file beside or under the list
//! ([`crate::features::file_preview`]).
//!
//! Keys: type to filter, `<C-n>`/`<C-p>` or `<Down>`/`<Up>` to move, `<CR>` to
//! open, `<C-t>` to reveal the file in the file tree, `<C-u>` clears the query,
//! `<C-w>` deletes a word, `<Esc>`/`<C-c>` closes.

use std::any::Any;
use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ruvi_core::editor::EditorState;
use ruvi_core::list_scroll::{default_scrolloff, list_scroll};
use ruvi_modal::{KeyCode, KeyPress};
#[cfg(test)]
use ruvi_tui::ui::{CellGrid, UiTheme};

use self::choose::Choosing;
use self::files::FilesSource;
use self::grep::GrepSource;
use self::lines::LinesSource;
use self::list::ListSource;
use self::pending::PendingSource;
use self::recent::RecentSource;
use self::resume::LastSearch;
use self::source::PickerSource;
use self::worker::PickerWorker;
use crate::config::PickerLayout;
use crate::external_plugins::{PENDING, PendingItem};
use crate::features::file_preview::FilePreview;
use crate::file_index::FileIndex;
use crate::plugin::TabRootFollower;
use crate::plugin::{HostRequest, LoadOn, PluginContext, PluginSpec};

pub(crate) use self::list::ListItem;
pub(crate) use self::themes::THEMES_COMMAND;
pub use self::worker::Hooks;

/// Name of the plugin.
pub const PLUGIN_NAME: &str = "picker";
/// Command that opens the file picker.
pub const FILES_COMMAND: &str = "picker.files";
/// Command that opens the live text search.
pub const GREP_COMMAND: &str = "picker.grep";
/// Command that opens the live text search over the open files.
pub(crate) const OPEN_GREP_COMMAND: &str = "picker.grep_open";
/// Command that lists the lines of the active buffer.
pub(crate) const LINES_COMMAND: &str = "picker.lines";
/// Command that lists the problems of the open files.
pub(crate) const PROBLEMS_COMMAND: &str = "picker.problems";
/// Command that lists what the active file defines.
pub(crate) const SYMBOLS_COMMAND: &str = "picker.symbols";
/// Command that searches what the project defines.
pub(crate) const PROJECT_SYMBOLS_COMMAND: &str = "picker.project_symbols";
/// Command that lists the recently used files.
pub(crate) const RECENT_COMMAND: &str = "picker.recent";
/// Command that lists the open tabs.
pub(crate) const TABS_COMMAND: &str = "picker.buffers";

/// Lifecycle spec: loaded on the first `picker.*` command.
#[must_use]
pub fn plugin_spec(
    root: PathBuf,
    have_nerd_font: bool,
    layout: PickerLayout,
    hooks: Hooks,
) -> PluginSpec {
    PluginSpec {
        name: PLUGIN_NAME,
        load_on: LoadOn::Lazy,
        events: &[],
        command_prefix: Some("picker"),
        factory: Box::new(move || {
            let mut picker = Picker::new(root, have_nerd_font, hooks);
            picker.set_layout(layout);
            Box::new(picker)
        }),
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
    /// The project's root, while another folder is being listed.
    project_root: Option<PathBuf>,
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
    /// What a list that opens ready to choose keeps.
    choosing: Choosing,
    /// Root currently being scanned on the worker, if any.
    scanning_root: Option<PathBuf>,
    /// Generation of the latest submitted scan job.
    active_scan_gen: u64,
    /// Where the text of the selected file goes.
    layout: PickerLayout,
    preview: FilePreview,
    /// The command that opened the search.
    command: &'static str,
    /// The search that closed last.
    last: Option<LastSearch>,
    /// The search to go back to when its answer comes.
    coming_back: Option<LastSearch>,
    /// The row to go back to, until the text or the row changes.
    restoring: Option<usize>,
}

impl Picker {
    /// Creates a closed picker for the project at `root`.
    #[must_use]
    pub fn new(root: PathBuf, have_nerd_font: bool, hooks: Hooks) -> Self {
        Self {
            source: None,
            tab_root: TabRootFollower::new(root.clone()),
            root,
            project_root: None,
            have_nerd_font,
            query: String::new(),
            selected: 0,
            scroll: Cell::new(0),
            scrolloff: default_scrolloff(),
            preview: FilePreview::new(Arc::clone(&hooks.wake)),
            layout: PickerLayout::default(),
            worker: PickerWorker::new(hooks),
            index_cache: HashMap::new(),
            choosing: Choosing::default(),
            scanning_root: None,
            active_scan_gen: 0,
            command: FILES_COMMAND,
            last: None,
            coming_back: None,
            restoring: None,
        }
    }

    /// `true` while the picker is showing.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.source.is_some()
    }

    #[cfg(test)]
    pub(crate) fn root(&self) -> &Path {
        &self.root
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

    /// Number of rows in the list.
    pub(crate) fn len(&self) -> usize {
        self.source.as_ref().map_or(0, |s| s.len())
    }

    /// Index of the highlighted match.
    #[must_use]
    pub const fn selected(&self) -> usize {
        self.selected
    }

    /// Shows the picker over `source`, with an empty query.
    /// `command` opens the same list again.
    fn show(&mut self, command: &'static str, source: impl PickerSource) {
        self.command = command;
        self.coming_back = None;
        self.restoring = None;
        self.source = Some(Box::new(source));
        self.query.clear();
        self.selected = 0;
        self.scroll.set(0);
        self.choosing = Choosing::default();
    }

    /// Shows the file picker immediately, scanning the project in the background if needed.
    pub fn open(&mut self) {
        self.poll();
        let (index, scanning) = self.prepare_index();
        self.show(
            FILES_COMMAND,
            FilesSource::new(index, scanning, self.have_nerd_font),
        );
    }

    /// Shows the file picker over `dir` instead of the project, until closed.
    pub(crate) fn open_in(&mut self, command: &'static str, dir: PathBuf) {
        self.project_root = Some(std::mem::replace(&mut self.root, dir));
        self.open();
        self.command = command;
    }

    /// Shows live text search immediately, scanning the project in the background if needed.
    pub fn open_grep(&mut self) {
        self.poll();
        let (index, scanning) = self.prepare_index();
        self.show(
            GREP_COMMAND,
            GrepSource::new(index, scanning, self.have_nerd_font),
        );
    }

    /// Shows the text search over the whole word `word`.
    pub(crate) fn open_word(&mut self, word: String) {
        self.poll();
        let (index, scanning) = self.prepare_index();
        let source = GrepSource::new(index, scanning, self.have_nerd_font);
        self.show(GREP_COMMAND, source.of_word(word.clone()));
        self.query = word;
        self.refilter();
    }

    /// Shows the picker over a fixed list: help, keys or commands.
    pub(crate) fn open_list(
        &mut self,
        command: &'static str,
        title: &'static str,
        items: Vec<ListItem>,
    ) {
        self.worker.cancel_grep();
        self.show(command, ListSource::new(title, items));
        self.refilter();
    }

    /// Shows the picker over the lines of the active buffer, from the
    /// cursor's line.
    pub(crate) fn open_lines(&mut self, editor: &EditorState) {
        self.worker.cancel_grep();
        self.show(LINES_COMMAND, LinesSource::new(editor));
        self.refilter();
        self.selected = self.source_as().map_or(0, LinesSource::start);
    }

    /// Shows the picker over what waits for the user.
    pub(crate) fn open_pending(&mut self, items: Vec<PendingItem>) {
        self.worker.cancel_grep();
        self.show(PENDING, PendingSource::new(items));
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
        self.show(
            RECENT_COMMAND,
            RecentSource::new(files, &self.root, self.have_nerd_font),
        );
        self.refilter();
    }

    /// Hides the picker and cancels any in-flight scan or grep while keeping completed caches.
    pub fn close(&mut self) {
        self.remember();
        self.source = None;
        self.preview.clear();
        if let Some(root) = self.project_root.take() {
            self.root = root;
        }
        self.worker.cancel_grep();
        if self.scanning_root.take().is_some() {
            self.worker.cancel_scan();
        }
    }

    fn refilter(&mut self) {
        self.poll();
        if let Some(source) = self.source.as_mut() {
            source.filter(&self.query);
        }
        self.dispatch_pending_grep(false);
        self.restoring = None;
        self.select_first();
    }

    fn move_selection(&mut self, delta: isize) {
        let len = self.len();
        if len == 0 {
            return;
        }
        self.restoring = None;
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
        if self.chooses() && self.choosing_key(key, cx) {
            return;
        }
        let ctrl = key.modifiers.ctrl;
        match key.code {
            KeyCode::Esc => self.cancel(cx),
            KeyCode::Char('c') if ctrl => self.cancel(cx),
            KeyCode::Enter => {
                let request = self.source.as_ref().and_then(|s| s.accept(self.selected));
                self.finish(request, cx);
            }
            KeyCode::Char('s') if ctrl => {
                let request = self.source.as_ref().and_then(|s| s.save(self.selected));
                self.finish(request, cx);
            }
            KeyCode::Char('t') if ctrl => {
                let request = self.source.as_ref().and_then(|s| s.reveal(self.selected));
                self.finish(request, cx);
            }
            KeyCode::Down => self.move_and_notify(1, cx),
            KeyCode::Up => self.move_and_notify(-1, cx),
            KeyCode::Char('n' | 'j') if ctrl => self.move_and_notify(1, cx),
            KeyCode::Char('p' | 'k') if ctrl => self.move_and_notify(-1, cx),
            KeyCode::Backspace => {
                if self.query.pop().is_some() {
                    self.refilter_and_notify(cx);
                }
            }
            KeyCode::Char('u') if ctrl => {
                if !self.query.is_empty() {
                    self.query.clear();
                    self.refilter_and_notify(cx);
                }
            }
            KeyCode::Char('w') if ctrl => {
                let before = self.query.len();
                self.delete_word();
                if self.query.len() != before {
                    self.refilter_and_notify(cx);
                }
            }
            KeyCode::Char(ch) if !ctrl && !key.modifiers.alt && !ch.is_control() => {
                self.query.push(ch);
                self.refilter_and_notify(cx);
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

#[path = "picker_layout.rs"]
mod layout;

#[path = "picker_preview.rs"]
mod preview;

#[path = "picker_source.rs"]
mod source;

#[path = "picker_worker.rs"]
mod worker;

#[path = "picker_files.rs"]
mod files;

#[path = "picker_grep.rs"]
mod grep;

#[path = "picker_list.rs"]
mod list;

#[path = "picker_lines.rs"]
mod lines;

#[path = "picker_pending.rs"]
mod pending;

#[path = "picker_symbols.rs"]
mod symbols;

#[path = "picker_problems.rs"]
mod problems;
#[path = "picker_project_symbols.rs"]
mod project_symbols;

#[path = "picker_open.rs"]
mod open;

#[path = "picker_resume.rs"]
mod resume;

#[path = "picker_jobs.rs"]
mod jobs;

#[path = "picker_choose.rs"]
pub(crate) mod choose;

#[path = "picker_recent.rs"]
mod recent;
#[path = "picker_themes.rs"]
mod themes;

#[cfg(test)]
#[path = "picker_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "picker_pending_tests.rs"]
mod pending_tests;

#[cfg(test)]
#[path = "picker_worker_tests.rs"]
mod worker_tests;
