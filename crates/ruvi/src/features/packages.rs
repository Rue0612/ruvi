//! The `:packages` screen: update, remove and roll back what is installed,
//! tree-sitter grammars, language servers and `[plugin.<name>]` plugins,
//! without leaving the editor.
//!
//! A window lists each installed language with its syntax and its server, then
//! the plugins, with the details of the selected row beside them. What
//! `config.toml` asks for, what failed and what was just removed are listed
//! too. The list is a read-only snapshot
//! ([`ruvi_core::packages::status`]); every change goes through the same
//! [`Manager`](ruvi_core::packages::manager::Manager) the command line uses, on
//! a worker thread, so the editor never blocks and two Ruvi instances never
//! change packages at once.
//!
//! Nothing runs until `:packages` is used: the plugin is created on the first
//! `packages.open` command and reads the disk only then.
//!
//! Keys: `j`/`k` or `<Down>`/`<Up>` move, `<Tab>` hides or shows the details,
//! `i` installs what a row lacks, `u` updates, `U` updates everything
//! outdated, `X` removes (with confirmation), `r` rolls back to the previous
//! version, `/` filters, `q`/`<Esc>` closes.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;

use ruvi_core::packages::manager::{Dirs, Kind, Wanted};
use ruvi_core::packages::status::{self, Entry};
use ruvi_core::packages::{Catalog, servers::ServerCatalog};
use ruvi_modal::{CommandId, KeyPress};
use ruvi_protocols::lsp::progress::ProgressEvent;
use ruvi_tui::ui::{CellGrid, MouseEvent, UiTheme};

use crate::config::XdgPaths;
use crate::plugin::{HostRequest, LoadOn, Plugin, PluginContext, PluginSpec};
use crate::service::Services;

#[path = "packages_actions.rs"]
mod actions;
#[path = "packages_details.rs"]
mod details;
#[path = "packages_info.rs"]
mod info;
#[path = "packages_jobs.rs"]
mod jobs;
#[path = "packages_keys.rs"]
mod keys;
#[path = "packages_layout.rs"]
mod layout;
#[path = "packages_list.rs"]
mod list;
#[path = "packages_mouse.rs"]
mod mouse;
#[path = "packages_render.rs"]
mod render;
#[path = "packages_rows.rs"]
mod rows;

use self::jobs::{Job, Notice, run_job};
use self::rows::{Key, Listing, Row};

/// Name of the plugin.
pub const PLUGIN_NAME: &str = "packages";
/// Command that opens the screen (`:packages`).
pub const OPEN_COMMAND: &str = "packages.open";
/// Progress token used by interactive `:packages` jobs.
const JOB_TOKEN: &str = "job";

/// How the screen reaches the rest of the editor from its worker thread.
#[derive(Clone)]
pub struct Hooks {
    /// Asks the event loop to redraw.
    pub wake: Arc<dyn Fn() + Send + Sync>,
    /// Called after a job installed, updated, removed or rolled back packages
    /// of this kind, so the editor can reload them.
    pub on_changed: Arc<dyn Fn(Kind) + Send + Sync>,
    /// Publishes progress events for running jobs to the shared progress overlay.
    pub on_progress: Arc<dyn Fn(ProgressEvent) + Send + Sync>,
}

type Catalogs = Box<dyn Fn() -> (Catalog, ServerCatalog) + Send + Sync>;

/// Everything a job needs, shared with worker threads.
struct Env {
    dirs: Dirs,
    services: Services,
    wanted: Wanted,
    catalogs: Catalogs,
    hooks: Hooks,
}

/// Lifecycle spec: loaded on the first `packages.*` command.
#[must_use]
pub fn plugin_spec(paths: XdgPaths, wanted: Wanted, details: bool, hooks: Hooks) -> PluginSpec {
    let dirs = crate::packages::dirs(&paths);
    let services = Services::new(paths.clone());
    let catalogs: Catalogs = Box::new(move || {
        let mut sink = std::io::sink();
        (
            crate::grammars::load_catalog(&paths, &mut sink),
            crate::servers::load_catalog(&paths, &mut sink),
        )
    });
    PluginSpec {
        name: PLUGIN_NAME,
        load_on: LoadOn::Lazy,
        events: &[],
        command_prefix: Some("packages"),
        factory: Box::new(move || {
            let mut screen = Packages::new(dirs, services, wanted, catalogs, hooks);
            screen.details_at_open = details;
            Box::new(screen)
        }),
    }
}

/// State written by worker threads and read by the UI.
#[derive(Default)]
struct Shared {
    entries: Vec<Entry>,
    rows: Vec<Row>,
    info: HashMap<Key, info::Info>,
    /// Removed since the screen was last closed: still listed, so `r` can
    /// bring them back.
    removed: HashSet<Key>,
    /// `true` once the first snapshot has finished loading.
    loaded: bool,
    /// What the running job is called; `Some` while a job runs.
    busy: Option<String>,
    notice: Option<Notice>,
    /// The last error of each package, until its next successful change.
    failures: HashMap<Key, String>,
}

/// A snapshot of the packages, as the screen shows it.
struct Snapshot {
    entries: Vec<Entry>,
    rows: Vec<Row>,
    info: HashMap<Key, info::Info>,
}

impl Shared {
    fn publish(&mut self, snapshot: Snapshot) {
        self.entries = snapshot.entries;
        self.rows = snapshot.rows;
        self.info = snapshot.info;
        self.loaded = true;
    }
}

/// A change waiting for `y`.
struct Confirm {
    job: Job,
    question: String,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    // A panicking worker must not take the screen down with it.
    shared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The built-in `:packages` screen.
pub struct Packages {
    env: Arc<Env>,
    shared: Arc<Mutex<Shared>>,
    open: bool,
    selected: usize,
    list: mouse::ListArea,
    confirm: Option<Confirm>,
    /// `true` while the details panel is shown.
    details: bool,
    /// What `[packages] details` asks for.
    details_at_open: bool,
    /// Vertical scroll offset inside the details panel.
    details_scroll: Cell<usize>,
    /// Visible content rows in the last rendered details panel.
    details_page: Cell<usize>,
    /// `true` while full-pane details mode is active on a small viewport.
    details_full: Cell<bool>,
    /// Whether the last rendered viewport could split list and details.
    can_split: Cell<bool>,
    /// Active `/` filter query.
    filter: String,
    /// `true` while typing into the `/` filter input.
    filtering: bool,
}

impl Packages {
    fn new(
        dirs: Dirs,
        services: Services,
        wanted: Wanted,
        catalogs: Catalogs,
        hooks: Hooks,
    ) -> Self {
        Self {
            env: Arc::new(Env {
                dirs,
                services,
                wanted,
                catalogs,
                hooks,
            }),
            shared: Arc::new(Mutex::new(Shared::default())),
            open: false,
            selected: 0,
            list: mouse::ListArea::default(),
            confirm: None,
            details: true,
            details_at_open: true,
            details_scroll: Cell::new(0),
            details_page: Cell::new(0),
            details_full: Cell::new(false),
            can_split: Cell::new(true),
            filter: String::new(),
            filtering: false,
        }
    }

    /// `true` while the screen is showing.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// Index of the highlighted row.
    #[must_use]
    pub const fn selected(&self) -> usize {
        self.selected
    }

    /// The rows as last read.
    #[must_use]
    pub fn entries(&self) -> Vec<Entry> {
        lock(&self.shared).entries.clone()
    }

    /// What the footer says right now.
    #[must_use]
    pub fn notice(&self) -> Option<String> {
        lock(&self.shared).notice.as_ref().map(|n| n.text.clone())
    }

    /// `true` while a job runs.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        lock(&self.shared).busy.is_some()
    }

    /// Shows the screen and reads the package state in the background.
    pub fn open(&mut self) {
        self.open = true;
        self.selected = 0;
        self.list.scroll.set(0);
        self.confirm = None;
        self.details = self.details_at_open;
        self.details_scroll.set(0);
        self.details_page.set(0);
        self.details_full.set(false);
        self.filter.clear();
        self.filtering = false;
        self.refresh();
    }

    /// Hides the screen. A running job keeps going, and what it says at its
    /// end shows the next time the screen opens.
    pub fn close(&mut self) {
        self.open = false;
        self.clear_notice();
        lock(&self.shared).removed.clear();
        self.confirm = None;
        self.details_scroll.set(0);
        self.details_full.set(false);
        self.filtering = false;
    }

    /// Re-reads the package state on a worker thread.
    fn refresh(&self) {
        let (env, shared) = (Arc::clone(&self.env), Arc::clone(&self.shared));
        let spawned = thread::Builder::new()
            .name("ruvi-packages-list".to_owned())
            .spawn(move || {
                let snapshot = read_entries(&env);
                lock(&shared).publish(snapshot);
                (env.hooks.wake)();
            });
        if spawned.is_err() {
            let mut s = lock(&self.shared);
            s.loaded = true;
            s.notice = Some(Notice::error("could not start a worker thread"));
        }
    }

    /// Starts `job` unless one is already running.
    fn start(&self, job: Job) {
        {
            let mut shared = lock(&self.shared);
            if let Some(running) = &shared.busy {
                shared.notice = Some(Notice::error(format!(
                    "Busy, {running} Wait for it to finish."
                )));
                return;
            }
            shared.busy = Some(job.label());
            shared.notice = None;
        }
        let (env, shared) = (Arc::clone(&self.env), Arc::clone(&self.shared));
        let spawned = thread::Builder::new()
            .name("ruvi-packages-job".to_owned())
            .spawn(move || run_job(&env, &shared, &job));
        if spawned.is_err() {
            let mut shared = lock(&self.shared);
            shared.busy = None;
            shared.notice = Some(Notice::error("could not start a worker thread"));
        }
    }

    fn set_notice(&self, notice: Notice) {
        lock(&self.shared).notice = Some(notice);
    }

    /// The rows that are installed, asked for, failed or just removed, and
    /// that match the filter.
    fn visible_rows(&self, shared: &Shared) -> Vec<Row> {
        let failed = |key: &Key| shared.failures.contains_key(key);
        self.listed(shared)
            .filter(|row| self.filter.is_empty() || row.matches(&failed, &self.filter))
            .cloned()
            .collect()
    }

    fn listed<'a>(&'a self, shared: &'a Shared) -> impl Iterator<Item = &'a Row> {
        shared.rows.iter().filter(move |row| {
            row.is_shown(&Listing {
                wanted: &self.env.wanted,
                failed: &|key| shared.failures.contains_key(key),
                removed: &shared.removed,
            })
        })
    }

    fn listed_count(&self, shared: &Shared) -> usize {
        self.listed(shared).count()
    }

    fn visible_len(&self) -> usize {
        let shared = lock(&self.shared);
        self.visible_rows(&shared).len()
    }

    fn select(&mut self, index: usize) {
        if self.selected != index {
            self.selected = index;
            self.details_scroll.set(0);
        }
    }

    fn clamp_selection(&mut self) {
        let len = self.visible_len();
        if len == 0 {
            self.select(0);
            self.list.scroll.set(0);
            self.details_full.set(false);
        } else {
            self.select(self.selected.min(len - 1));
        }
    }

    fn move_selection(&mut self, delta: isize) {
        let len = self.visible_len();
        if len == 0 {
            self.select(0);
            return;
        }
        let next = self.selected.saturating_add_signed(delta).min(len - 1);
        self.select(next);
    }

    fn scroll_details(&self, delta: isize) {
        let next = self.details_scroll.get().saturating_add_signed(delta);
        self.details_scroll.set(next);
    }

    fn scroll_details_half_page(&self, dir: isize) {
        let step = (self.details_page.get() / 2).max(1).cast_signed();
        self.scroll_details(dir.saturating_mul(step));
    }

    fn scroll_details_page(&self, dir: isize) {
        let step = self.details_page.get().max(1).cast_signed();
        self.scroll_details(dir.saturating_mul(step));
    }

    fn selected_row(&self) -> Option<Row> {
        let shared = lock(&self.shared);
        let mut visible = self.visible_rows(&shared);
        let index = self.selected.min(visible.len().checked_sub(1)?);
        Some(visible.swap_remove(index))
    }

    fn clear_notice(&self) {
        lock(&self.shared).notice = None;
    }
}

/// Reads the package state from disk.
fn read_entries(env: &Env) -> Snapshot {
    let (grammars, servers) = (env.catalogs)();
    let entries = status::snapshot(
        &env.dirs,
        &grammars,
        &servers,
        &env.wanted.plugins,
        &env.wanted.extra_paths,
    );
    Snapshot {
        rows: rows::build(&entries, &grammars, &servers),
        info: info::collect(&entries, &env.dirs, &env.wanted, &grammars, &servers),
        entries,
    }
}

impl Plugin for Packages {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn handle_command(&mut self, cmd: &CommandId, _cx: &mut PluginContext<'_>) -> bool {
        if cmd.as_str() == OPEN_COMMAND {
            self.open();
            true
        } else {
            false
        }
    }

    fn has_focus(&self) -> bool {
        self.open
    }

    fn release_keys(&mut self) -> bool {
        let asks = self.confirm.is_some();
        if !asks {
            self.close();
        }
        !asks
    }

    fn handle_key(&mut self, key: KeyPress, cx: &mut PluginContext<'_>) {
        if self.opens_command_line(key) {
            cx.request(HostRequest::CommandLine(String::new()));
        } else {
            self.handle_key_inner(key);
        }
    }

    fn handle_mouse(&mut self, mouse: MouseEvent, _cx: &mut PluginContext<'_>) -> bool {
        self.mouse(mouse)
    }

    fn render(&self, grid: &mut CellGrid, theme: &UiTheme) {
        self.render_into_grid(grid, theme);
    }
}

#[cfg(test)]
#[path = "packages_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "packages_job_tests.rs"]
mod job_tests;

#[cfg(test)]
#[path = "packages_render_tests.rs"]
mod render_tests;

#[cfg(test)]
#[path = "packages_details_tests.rs"]
mod details_tests;
