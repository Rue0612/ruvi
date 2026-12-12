//! The `:Packages` screen: install, update, remove and roll back tree-sitter
//! grammars, language servers and `[[plugin]]` plugins without leaving the editor.
//!
//! A rounded float lists every package the catalogs know and every package
//! that is installed, with where it stands (installed, update available, not
//! installed, found in `$PATH`, ...). The list is a read-only snapshot
//! ([`ruvi_core::packages::status`]); every change goes through the same
//! [`Manager`] the command line uses, on a worker thread, so the editor never
//! blocks and two Ruvi instances never change packages at once.
//!
//! Nothing runs until `:Packages` is used: the plugin is created on the first
//! `packages.open` command and reads the disk only then.
//!
//! Keys: `j`/`k` or `<Down>`/`<Up>` move, `i` installs, `u` updates, `U`
//! updates everything outdated, `X` removes, `r` rolls back to the previous
//! version, `q`/`<Esc>` closes.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;

use ruvi_core::packages::manager::{Dirs, Kind, Manager, Outcome, Report, Wanted};
use ruvi_core::packages::status::{self, Entry, State};
use ruvi_core::packages::{Catalog, PackageError, servers::ServerCatalog};
use ruvi_modal::{CommandId, KeyCode, KeyPress};
use ruvi_tui::ui::{
    CellGrid, CellModifiers, Color, MouseEvent, MouseKind, UiTheme, draw_rounded_box,
};

use super::file_tree::{display_width, write_sanitized_graphemes};
use crate::config::XdgPaths;
use crate::plugin::{LoadOn, Plugin, PluginContext, PluginSpec};

/// Name of the plugin.
pub const PLUGIN_NAME: &str = "packages";
/// Command that opens the screen (`:Packages`).
pub const OPEN_COMMAND: &str = "packages.open";
/// Rows moved per mouse wheel notch.
const WHEEL_ROWS: usize = 3;

/// How the screen reaches the rest of the editor from its worker thread.
#[derive(Clone)]
pub struct Hooks {
    /// Asks the event loop to redraw.
    pub wake: Arc<dyn Fn() + Send + Sync>,
    /// Called after a job installed, updated, removed or rolled back packages
    /// of this kind, so the editor can reload them.
    pub on_changed: Arc<dyn Fn(Kind) + Send + Sync>,
}

type Catalogs = Box<dyn Fn() -> (Catalog, ServerCatalog) + Send + Sync>;

/// Everything a job needs, shared with worker threads.
struct Env {
    dirs: Dirs,
    wanted: Wanted,
    catalogs: Catalogs,
    hooks: Hooks,
}

/// Lifecycle spec: loaded on the first `packages.*` command.
pub fn plugin_spec(paths: XdgPaths, wanted: Wanted, hooks: Hooks) -> PluginSpec {
    let dirs = crate::packages::dirs(&paths);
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
        factory: Box::new(move || Box::new(Packages::new(dirs, wanted, catalogs, hooks))),
    }
}

/// One change to packages.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Job {
    Install(Kind, String),
    Update(Kind, String),
    /// Update every installed package that is behind the catalog.
    UpdateOutdated(Vec<(Kind, String)>),
    Remove(Kind, String),
    Rollback(Kind, String),
}

impl Job {
    /// What the header shows while the job runs.
    fn label(&self) -> String {
        match self {
            Self::Install(_, n) => format!("installing {n}..."),
            Self::Update(_, n) => format!("updating {n}..."),
            Self::UpdateOutdated(list) => format!("updating {} packages...", list.len()),
            Self::Remove(_, n) => format!("removing {n}..."),
            Self::Rollback(_, n) => format!("rolling back {n}..."),
        }
    }
}

/// A message under the list.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Notice {
    text: String,
    error: bool,
}

impl Notice {
    fn info(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            error: false,
        }
    }

    fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            error: true,
        }
    }
}

/// State written by worker threads and read by the UI.
#[derive(Default)]
struct Shared {
    entries: Vec<Entry>,
    /// What the running job is called; `Some` while a job runs.
    busy: Option<String>,
    notice: Option<Notice>,
    /// The last error of each package, until its next successful change.
    failures: HashMap<(Kind, String), String>,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    // A panicking worker must not take the screen down with it.
    shared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The built-in `:Packages` screen.
pub struct Packages {
    env: Arc<Env>,
    shared: Arc<Mutex<Shared>>,
    open: bool,
    selected: usize,
    scroll: usize,
}

impl Packages {
    fn new(dirs: Dirs, wanted: Wanted, catalogs: Catalogs, hooks: Hooks) -> Self {
        Self {
            env: Arc::new(Env {
                dirs,
                wanted,
                catalogs,
                hooks,
            }),
            shared: Arc::new(Mutex::new(Shared::default())),
            open: false,
            selected: 0,
            scroll: 0,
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
        self.scroll = 0;
        self.refresh();
    }

    /// Hides the screen. A running job keeps going.
    pub fn close(&mut self) {
        self.open = false;
    }

    /// Re-reads the package state on a worker thread.
    fn refresh(&self) {
        let (env, shared) = (Arc::clone(&self.env), Arc::clone(&self.shared));
        let spawned = thread::Builder::new()
            .name("ruvi-packages-list".to_owned())
            .spawn(move || {
                let entries = read_entries(&env);
                lock(&shared).entries = entries;
                (env.hooks.wake)();
            });
        if spawned.is_err() {
            lock(&self.shared).notice = Some(Notice::error("could not start a worker thread"));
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

    fn move_selection(&mut self, delta: isize) {
        let len = lock(&self.shared).entries.len();
        if len == 0 {
            self.selected = 0;
            return;
        }
        self.selected = self.selected.saturating_add_signed(delta).min(len - 1);
    }

    fn selected_entry(&self) -> Option<Entry> {
        lock(&self.shared).entries.get(self.selected).cloned()
    }

    fn install_selected(&self) {
        let Some(e) = self.selected_entry() else {
            return;
        };
        match &e.state {
            State::Available | State::InPath(_) => self.start(Job::Install(e.kind, e.name)),
            State::Installed => self.set_notice(Notice::info(format!(
                "{} is already installed and up to date.",
                e.name
            ))),
            State::Outdated => self.set_notice(Notice::info(format!(
                "{} is installed. Press u to update it.",
                e.name
            ))),
            State::Unsupported => self.set_notice(Notice::error(format!(
                "Ruvi has no build of {} for this platform.",
                e.name
            ))),
            State::Unlisted => self.set_notice(Notice::error(format!(
                "{} is not in {}, so it cannot be installed again.",
                e.name,
                unlisted_where(e.kind)
            ))),
        }
    }

    fn update_selected(&self) {
        let Some(e) = self.selected_entry() else {
            return;
        };
        match e.state {
            State::Outdated => self.start(Job::Update(e.kind, e.name)),
            // Whether a newer release exists is only known by asking the
            // repository, which the list never does.
            State::Installed if e.kind == Kind::Plugin => {
                self.start(Job::Update(e.kind, e.name));
            }
            State::Installed => {
                self.set_notice(Notice::info(format!("{} is already up to date.", e.name)))
            }
            State::Unlisted => self.set_notice(Notice::error(format!(
                "{} is not in {}, so there is nothing to update it to.",
                e.name,
                unlisted_where(e.kind)
            ))),
            _ => self.set_notice(Notice::error(format!(
                "{} is not installed. Press i to install it.",
                e.name
            ))),
        }
    }

    fn update_all(&self) {
        let outdated: Vec<(Kind, String)> = lock(&self.shared)
            .entries
            .iter()
            .filter(|e| {
                e.state == State::Outdated
                    || (e.kind == Kind::Plugin && e.state == State::Installed)
            })
            .map(|e| (e.kind, e.name.clone()))
            .collect();
        if outdated.is_empty() {
            self.set_notice(Notice::info("Everything is up to date."));
        } else {
            self.start(Job::UpdateOutdated(outdated));
        }
    }

    fn remove_selected(&self) {
        let Some(e) = self.selected_entry() else {
            return;
        };
        if e.is_installed() {
            self.start(Job::Remove(e.kind, e.name));
        } else {
            self.set_notice(Notice::error(format!(
                "{} is not installed by Ruvi, so there is nothing to remove.",
                e.name
            )));
        }
    }

    fn rollback_selected(&self) {
        let Some(e) = self.selected_entry() else {
            return;
        };
        if e.previous {
            self.start(Job::Rollback(e.kind, e.name));
        } else {
            self.set_notice(Notice::error(format!(
                "{} has no previous version to roll back to.",
                e.name
            )));
        }
    }

    fn handle_key_inner(&mut self, key: KeyPress) {
        lock(&self.shared).notice = None;
        let ctrl = key.modifiers.ctrl;
        match key.code {
            KeyCode::Esc => self.close(),
            KeyCode::Char('c' | 'q') if ctrl => self.close(),
            KeyCode::Down => self.move_selection(1),
            KeyCode::Up => self.move_selection(-1),
            KeyCode::Char('n' | 'j') if ctrl => self.move_selection(1),
            KeyCode::Char('p' | 'k') if ctrl => self.move_selection(-1),
            KeyCode::Char(_) if ctrl || key.modifiers.alt => {}
            KeyCode::Char('q') => self.close(),
            KeyCode::Char('j') => self.move_selection(1),
            KeyCode::Char('k') => self.move_selection(-1),
            KeyCode::Char('g') => self.selected = 0,
            KeyCode::Char('G') => self.selected = usize::MAX / 2,
            KeyCode::Char('i') => self.install_selected(),
            KeyCode::Char('u') => self.update_selected(),
            KeyCode::Char('U') => self.update_all(),
            KeyCode::Char('X') => self.remove_selected(),
            KeyCode::Char('r') => self.rollback_selected(),
            _ => {}
        }
        if self.selected == usize::MAX / 2 {
            self.selected = lock(&self.shared).entries.len().saturating_sub(1);
        }
    }
}

/// Reads the package state from disk.
fn read_entries(env: &Env) -> Vec<Entry> {
    let (grammars, servers) = (env.catalogs)();
    status::snapshot(
        &env.dirs,
        &grammars,
        &servers,
        &env.wanted.plugins,
        &env.wanted.extra_paths,
    )
}

/// Runs `job`, then publishes the result and a fresh package list.
fn run_job(env: &Env, shared: &Mutex<Shared>, job: &Job) {
    let result = execute(env, job);
    let entries = read_entries(env);
    let (notice, failures, changed) = summarize(job, &result, &env.wanted);
    {
        let mut s = lock(shared);
        s.entries = entries;
        s.busy = None;
        s.notice = Some(notice);
        for (key, error) in failures {
            match error {
                Some(error) => {
                    s.failures.insert(key, error);
                }
                None => {
                    s.failures.remove(&key);
                }
            }
        }
    }
    for kind in changed {
        (env.hooks.on_changed)(kind);
    }
    (env.hooks.wake)();
}

fn execute(env: &Env, job: &Job) -> Result<Report, PackageError> {
    let (grammars, servers) = (env.catalogs)();
    let manager = Manager::open(&env.dirs, &grammars, &servers, false)?
        .with_plugins(env.wanted.plugins.clone());
    match job {
        Job::Install(kind, name) => manager.install(*kind, std::slice::from_ref(name)),
        Job::Update(kind, name) => manager.update(*kind, std::slice::from_ref(name)),
        Job::Remove(kind, name) => manager.remove(*kind, std::slice::from_ref(name)),
        Job::Rollback(kind, name) => manager.rollback(*kind, std::slice::from_ref(name)),
        Job::UpdateOutdated(list) => {
            let mut report = Report::default();
            for kind in [Kind::Server, Kind::Grammar, Kind::Plugin] {
                let names: Vec<String> = list
                    .iter()
                    .filter(|(k, _)| *k == kind)
                    .map(|(_, n)| n.clone())
                    .collect();
                if !names.is_empty() {
                    report.changes.extend(manager.update(kind, &names)?.changes);
                }
            }
            Ok(report)
        }
    }
}

type FailureUpdates = Vec<((Kind, String), Option<String>)>;

/// Turns a job's result into the footer message, failures to remember or
/// forget per package, and the kinds of package that changed on disk.
fn summarize(
    job: &Job,
    result: &Result<Report, PackageError>,
    wanted: &Wanted,
) -> (Notice, FailureUpdates, Vec<Kind>) {
    let report = match result {
        Ok(report) => report,
        Err(PackageError::Busy) => {
            return (
                Notice::error(
                    "Another Ruvi is changing packages right now. Try again in a moment.",
                ),
                Vec::new(),
                Vec::new(),
            );
        }
        Err(e) => {
            return (
                Notice::error(format!("Failed: {e}")),
                Vec::new(),
                Vec::new(),
            );
        }
    };
    let mut failures: FailureUpdates = Vec::new();
    let mut texts: Vec<String> = Vec::new();
    let mut any_error = false;
    for change in &report.changes {
        let key = (change.kind, change.name.clone());
        if let Outcome::Failed(e) = &change.outcome {
            any_error = true;
            failures.push((key, Some(e.to_string())));
        } else {
            failures.push((key, None));
        }
        texts.push(capitalize(&change.to_string()));
    }
    if let Job::Remove(kind, name) = job
        && !report.failed()
        && listed(wanted, *kind, name)
    {
        texts.push(match kind {
            Kind::Plugin => format!(
                "{name} is a [[plugin]] entry in config.toml, so Ruvi installs it again at the next start"
            ),
            _ => format!("{name} is in ensure_installed, so Ruvi installs it again at the next start"),
        });
    }
    let text = if texts.is_empty() {
        "Nothing to do.".to_owned()
    } else {
        texts.join(". ")
    };
    let changed = [Kind::Server, Kind::Grammar, Kind::Plugin]
        .into_iter()
        .filter(|k| report.changed(*k))
        .collect();
    let notice = if any_error {
        Notice::error(text)
    } else {
        Notice::info(text)
    };
    (notice, failures, changed)
}

fn listed(wanted: &Wanted, kind: Kind, name: &str) -> bool {
    let list = match kind {
        Kind::Grammar => &wanted.grammars,
        Kind::Server => &wanted.servers,
        // Plugins are declared by `[[plugin]]` entries, not by a name list.
        Kind::Plugin => return wanted.plugins.iter().any(|p| p.name == name),
    };
    list.iter().any(|n| n == name)
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// What a row says about itself.
struct RowText {
    label: &'static str,
    version: String,
    color: Color,
}

fn row_text(e: &Entry, failed: bool, theme: &UiTheme) -> RowText {
    let version = |v: &Option<String>| v.clone().unwrap_or_default();
    let (label, version, color) = match &e.state {
        _ if failed => ("failed", version(&e.installed), theme.packages_failed_fg),
        State::Installed => ("installed", version(&e.installed), theme.packages_ok_fg),
        // A plugin's entry asks for a release range, not one version.
        State::Outdated if e.kind == Kind::Plugin => (
            "update available",
            format!(
                "{} (wants {})",
                version(&e.installed),
                version(&e.available)
            ),
            theme.packages_outdated_fg,
        ),
        State::Outdated => (
            "update available",
            format!("{} -> {}", version(&e.installed), version(&e.available)),
            theme.packages_outdated_fg,
        ),
        State::Available => ("not installed", version(&e.available), theme.gutter_fg),
        State::InPath(path) => (
            "found in PATH",
            path.display().to_string(),
            theme.packages_ok_fg,
        ),
        State::Unsupported => ("no build for this platform", String::new(), theme.gutter_fg),
        State::Unlisted if e.kind == Kind::Plugin => {
            ("not in config", version(&e.installed), theme.gutter_fg)
        }
        State::Unlisted => ("not in catalog", version(&e.installed), theme.gutter_fg),
    };
    RowText {
        label,
        version,
        color,
    }
}

/// Where a package that is installed but unlisted would have to be listed.
const fn unlisted_where(kind: Kind) -> &'static str {
    match kind {
        Kind::Plugin => "config.toml as a [[plugin]] entry",
        Kind::Grammar | Kind::Server => "the catalog",
    }
}

fn kind_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Grammar => "grammar",
        Kind::Server => "server",
        Kind::Plugin => "plugin",
    }
}

const HINTS: &str = "i install  u update  U update all  X remove  r rollback  q close";

impl Packages {
    fn geometry(cols: u16, rows: u16) -> (u16, u16, u16, u16) {
        let width = (u32::from(cols) * 85 / 100)
            .clamp(20, 130)
            .min(u32::from(cols)) as u16;
        let height = (u32::from(rows) * 80 / 100)
            .clamp(8, 40)
            .min(u32::from(rows)) as u16;
        (
            rows.saturating_sub(height) / 2,
            cols.saturating_sub(width) / 2,
            width,
            height,
        )
    }

    /// Draws the screen on top of the editor.
    pub fn render_into_grid(&self, grid: &mut CellGrid, theme: &UiTheme) {
        if !self.open {
            return;
        }
        let (cols, rows) = (grid.width(), grid.height());
        if cols < 20 || rows < 8 {
            return;
        }
        let (top, left, width, height) = Self::geometry(cols, rows);
        draw_rounded_box(
            grid,
            top,
            left,
            width,
            height,
            Some("Packages"),
            theme.float_border_fg,
            theme.float_bg,
        );
        let inner_cols = usize::from(width.saturating_sub(2));
        let inner_rows = usize::from(height.saturating_sub(2));
        let base_col = left + 1;
        let shared = lock(&self.shared);
        let put = |grid: &mut CellGrid, row: u16, off: usize, text: &str, fg, bg, m| {
            write_sanitized_graphemes(grid, row, base_col, off, inner_cols, text, fg, bg, m)
        };

        // Header: counts, or what the running job is doing.
        let installed = shared.entries.iter().filter(|e| e.is_installed()).count();
        let outdated = shared
            .entries
            .iter()
            .filter(|e| e.state == State::Outdated)
            .count();
        let (header, header_fg) = match &shared.busy {
            Some(busy) => (format!("Working: {busy}"), theme.packages_busy_fg),
            None if shared.entries.is_empty() => {
                ("Reading packages...".to_owned(), theme.gutter_fg)
            }
            None => (
                format!(
                    "{installed} installed, {outdated} with updates, {} known",
                    shared.entries.len()
                ),
                theme.float_title_fg,
            ),
        };
        put(
            grid,
            top + 1,
            0,
            &header,
            header_fg,
            theme.float_bg,
            CellModifiers::BOLD,
        );

        // Footer: a message, else the selected package's last error, else the keys.
        let footer_row = top + height - 2;
        let failure = shared
            .entries
            .get(self.selected)
            .and_then(|e| shared.failures.get(&(e.kind, e.name.clone())));
        let (footer, footer_fg) = match (&shared.notice, failure) {
            (Some(n), _) if n.error => (n.text.clone(), theme.packages_failed_fg),
            (Some(n), _) => (n.text.clone(), theme.float_fg),
            (None, Some(f)) => (f.clone(), theme.packages_failed_fg),
            (None, None) => (HINTS.to_owned(), theme.gutter_fg),
        };
        put(
            grid,
            footer_row,
            0,
            &footer,
            footer_fg,
            theme.float_bg,
            CellModifiers::NONE,
        );

        // List.
        let list_rows = inner_rows.saturating_sub(3);
        let name_w = shared
            .entries
            .iter()
            .map(|e| display_width(&e.name))
            .max()
            .unwrap_or(0)
            .clamp(8, 28);
        let scroll = list_scroll(self.scroll, self.selected, shared.entries.len(), list_rows);
        for (vis, entry) in shared
            .entries
            .iter()
            .skip(scroll)
            .take(list_rows)
            .enumerate()
        {
            let row = top + 2 + u16::try_from(vis).unwrap_or(0);
            let selected = scroll + vis == self.selected;
            let bg = if selected {
                theme.cursorline_bg
            } else {
                theme.float_bg
            };
            for off in 0..inner_cols {
                let c = base_col + u16::try_from(off).unwrap_or(0);
                grid.set_cell_with_char(row, c, ' ', theme.float_fg, bg, None, CellModifiers::NONE);
            }
            let failed = shared
                .failures
                .contains_key(&(entry.kind, entry.name.clone()));
            let text = row_text(entry, failed, theme);
            // Columns: name, kind, state, version.
            let kind_col = 1 + name_w + 2;
            let state_col = kind_col + 9;
            let version_col = state_col + 27;
            write_sanitized_graphemes(
                grid,
                row,
                base_col,
                1,
                kind_col - 1,
                &entry.name,
                theme.float_fg,
                bg,
                CellModifiers::NONE,
            );
            put(
                grid,
                row,
                kind_col,
                kind_label(entry.kind),
                theme.gutter_fg,
                bg,
                CellModifiers::NONE,
            );
            put(
                grid,
                row,
                state_col,
                text.label,
                text.color,
                bg,
                CellModifiers::NONE,
            );
            if !text.version.is_empty() {
                put(
                    grid,
                    row,
                    version_col,
                    &text.version,
                    theme.float_fg,
                    bg,
                    CellModifiers::NONE,
                );
            }
        }
    }
}

const fn list_scroll(stored: usize, selected: usize, total: usize, rows: usize) -> usize {
    if rows == 0 || total <= rows {
        return 0;
    }
    let mut scroll = if stored > total - rows {
        total - rows
    } else {
        stored
    };
    if selected < scroll {
        scroll = selected;
    } else if selected >= scroll + rows {
        scroll = selected + 1 - rows;
    }
    scroll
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

    fn handle_key(&mut self, key: KeyPress, _cx: &mut PluginContext<'_>) {
        self.handle_key_inner(key);
    }

    fn handle_mouse(&mut self, mouse: MouseEvent, _cx: &mut PluginContext<'_>) -> bool {
        match mouse.kind {
            MouseKind::ScrollDown => self.move_selection(WHEEL_ROWS as isize),
            MouseKind::ScrollUp => self.move_selection(-(WHEEL_ROWS as isize)),
            _ => return false,
        }
        true
    }

    fn render(&self, grid: &mut CellGrid, theme: &UiTheme) {
        self.render_into_grid(grid, theme);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::PluginHost;
    use ruvi_core::editor::EditorState;
    use ruvi_modal::{KeyModifiers, KeymapRegistry};
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    const CATALOG: &str = r#"
        [[server]]
        name = "alpha"
        command = ["ruvi-test-no-such-alpha"]
        version = "1.0.0"
        [server.cargo]
        crate = "alpha"
        version = "1.0.0"

        [[server]]
        name = "omega"
        command = ["ruvi-test-no-such-omega"]
        version = "1.0.0"
    "#;

    struct Rig {
        _tmp: tempfile::TempDir,
        dirs: Dirs,
        screen: Packages,
        wakes: Arc<AtomicUsize>,
        changed: Arc<Mutex<Vec<Kind>>>,
    }

    fn dirs(root: &Path) -> Dirs {
        Dirs {
            grammars: root.join("grammars"),
            servers: root.join("servers"),
            plugins: root.join("plugins"),
            lock_file: root.join("packages.lock"),
            guard: root.join("guard"),
        }
    }

    fn install_alpha(dirs: &Dirs) {
        let pkg = dirs.servers.join("alpha");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(pkg.join("alpha"), "").unwrap();
        std::fs::write(
            pkg.join("server.toml"),
            "name = \"alpha\"\nversion = \"1.0.0\"\nbin = \"alpha\"\n\
             [cargo]\ncrate = \"alpha\"\nversion = \"1.0.0\"\n",
        )
        .unwrap();
    }

    impl Rig {
        fn new(wanted: Wanted) -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let dirs = dirs(tmp.path());
            let wakes = Arc::new(AtomicUsize::new(0));
            let changed = Arc::new(Mutex::new(Vec::new()));
            let hooks = Hooks {
                wake: {
                    let wakes = Arc::clone(&wakes);
                    Arc::new(move || {
                        wakes.fetch_add(1, Ordering::SeqCst);
                    })
                },
                on_changed: {
                    let changed = Arc::clone(&changed);
                    Arc::new(move |kind| changed.lock().unwrap().push(kind))
                },
            };
            let catalogs: Catalogs = Box::new(|| {
                (
                    Catalog::default(),
                    ServerCatalog::from_toml(CATALOG).unwrap(),
                )
            });
            let screen = Packages::new(dirs.clone(), wanted, catalogs, hooks);
            Self {
                _tmp: tmp,
                dirs,
                screen,
                wakes,
                changed,
            }
        }

        fn wait_idle(&self) {
            let start = Instant::now();
            loop {
                let idle = {
                    let s = lock(&self.screen.shared);
                    s.busy.is_none() && !s.entries.is_empty()
                };
                if idle {
                    return;
                }
                assert!(start.elapsed() < Duration::from_secs(20), "timed out");
                thread::sleep(Duration::from_millis(5));
            }
        }

        fn open(&mut self) {
            self.screen.open();
            self.wait_idle();
        }

        fn press(&mut self, ch: char) {
            self.screen.handle_key_inner(KeyPress::char(ch));
        }

        fn names(&self) -> Vec<String> {
            self.screen.entries().into_iter().map(|e| e.name).collect()
        }

        fn state_of(&self, name: &str) -> State {
            self.screen
                .entries()
                .into_iter()
                .find(|e| e.name == name)
                .unwrap()
                .state
        }

        fn text(&self) -> String {
            let mut grid = CellGrid::new(110, 30);
            self.screen.render_into_grid(&mut grid, &UiTheme::default());
            (0..30)
                .map(|r| grid.row_text(r))
                .collect::<Vec<_>>()
                .join("\n")
        }
    }

    #[test]
    fn nothing_is_loaded_or_read_until_packages_is_opened() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = XdgPaths::from_dirs(
            tmp.path().join("config"),
            tmp.path().join("data"),
            tmp.path().join("state"),
        );
        let hooks = Hooks {
            wake: Arc::new(|| {}),
            on_changed: Arc::new(|_| {}),
        };
        let mut host = PluginHost::new();
        host.register(plugin_spec(paths, Wanted::default(), hooks));
        assert!(!host.is_loaded(PLUGIN_NAME));
        assert!(!host.has_focus());
        assert!(std::fs::read_dir(tmp.path()).unwrap().next().is_none());

        let reqs = host.dispatch_command(
            &CommandId::new(OPEN_COMMAND),
            &EditorState::new(),
            &KeymapRegistry::new(),
            (100, 30),
        );
        assert_eq!(reqs, Some(vec![]));
        assert!(host.has_focus());
        let screen = host.get_mut::<Packages>().unwrap();
        assert!(screen.is_open());
        screen.close();
        assert!(!host.has_focus());
    }

    #[test]
    fn lists_every_known_package_with_its_state() {
        let mut rig = Rig::new(Wanted::default());
        install_alpha(&rig.dirs);
        rig.open();
        assert_eq!(rig.names(), ["alpha", "omega"]);
        assert_eq!(rig.state_of("alpha"), State::Installed);
        assert_eq!(rig.state_of("omega"), State::Unsupported);
        let text = rig.text();
        assert!(text.contains("Packages"), "{text}");
        assert!(text.contains("alpha"), "{text}");
        assert!(text.contains("installed"), "{text}");
        assert!(text.contains("no build for this platform"), "{text}");
        assert!(
            text.contains("1 installed, 0 with updates, 2 known"),
            "{text}"
        );
        assert!(text.contains("i install"), "{text}");
    }

    #[test]
    fn remove_then_rollback_run_in_the_background() {
        let mut rig = Rig::new(Wanted::default());
        install_alpha(&rig.dirs);
        rig.open();

        rig.press('X');
        rig.wait_idle();
        assert_eq!(rig.state_of("alpha"), State::Available);
        let notice = rig.screen.notice().unwrap();
        assert!(notice.starts_with("Removed server alpha"), "{notice}");
        assert!(rig.screen.entries()[0].previous);
        assert_eq!(*rig.changed.lock().unwrap(), [Kind::Server]);
        assert!(rig.wakes.load(Ordering::SeqCst) > 0);

        rig.press('r');
        rig.wait_idle();
        assert_eq!(rig.state_of("alpha"), State::Installed);
        let notice = rig.screen.notice().unwrap();
        assert!(notice.starts_with("Rolled back server alpha"), "{notice}");
    }

    #[test]
    fn removing_a_package_from_ensure_installed_says_it_comes_back() {
        let wanted = Wanted {
            servers: vec!["alpha".to_owned()],
            ..Wanted::default()
        };
        let mut rig = Rig::new(wanted);
        install_alpha(&rig.dirs);
        rig.open();
        rig.press('X');
        rig.wait_idle();
        let notice = rig.screen.notice().unwrap();
        assert!(notice.contains("ensure_installed"), "{notice}");
    }

    #[test]
    fn a_failed_change_shows_a_clear_error_on_its_row() {
        let mut rig = Rig::new(Wanted::default());
        rig.open();
        let report = Report {
            changes: vec![ruvi_core::packages::manager::Change {
                kind: Kind::Server,
                name: "alpha".to_owned(),
                outcome: Outcome::Failed(PackageError::Install {
                    name: "alpha".to_owned(),
                    message: "cargo is not installed".to_owned(),
                }),
            }],
        };
        let job = Job::Install(Kind::Server, "alpha".to_owned());
        let (notice, failures, changed) = summarize(&job, &Ok(report), &Wanted::default());
        assert!(notice.error);
        assert!(
            notice.text.contains("cargo is not installed"),
            "{}",
            notice.text
        );
        assert!(changed.is_empty());
        {
            let mut s = lock(&rig.screen.shared);
            for (key, error) in failures {
                s.failures.insert(key, error.unwrap());
            }
        }
        let text = rig.text();
        assert!(text.contains("failed"), "{text}");
        assert!(text.contains("cargo is not installed"), "{text}");
    }

    #[test]
    fn a_job_that_cannot_start_reports_the_error() {
        let (notice, failures, changed) = summarize(
            &Job::Update(Kind::Grammar, "rust".to_owned()),
            &Err(PackageError::Lock("denied".to_owned())),
            &Wanted::default(),
        );
        assert!(
            notice.error && notice.text.starts_with("Failed:"),
            "{}",
            notice.text
        );
        assert!(failures.is_empty() && changed.is_empty());
    }

    #[test]
    fn jobs_wait_for_another_ruvi_instead_of_blocking() {
        let mut rig = Rig::new(Wanted::default());
        install_alpha(&rig.dirs);
        rig.open();
        let (grammars, servers) = (
            Catalog::default(),
            ServerCatalog::from_toml(CATALOG).unwrap(),
        );
        let dirs = rig.dirs.clone();
        let held = Manager::open(&dirs, &grammars, &servers, true).unwrap();
        rig.press('X');
        rig.wait_idle();
        let notice = rig.screen.notice().unwrap();
        assert!(notice.contains("Another Ruvi"), "{notice}");
        assert_eq!(rig.state_of("alpha"), State::Installed);
        drop(held);
        rig.press('X');
        rig.wait_idle();
        assert_eq!(rig.state_of("alpha"), State::Available);
    }

    #[test]
    fn a_second_job_is_refused_while_one_runs() {
        let mut rig = Rig::new(Wanted::default());
        install_alpha(&rig.dirs);
        rig.open();
        lock(&rig.screen.shared).busy = Some("installing x...".to_owned());
        rig.press('X');
        let notice = rig.screen.notice().unwrap();
        assert!(notice.starts_with("Busy"), "{notice}");
        assert_eq!(rig.state_of("alpha"), State::Installed);
        assert!(rig.text().contains("Working: installing x..."));
    }

    #[test]
    fn keys_that_do_not_apply_explain_why() {
        let mut rig = Rig::new(Wanted::default());
        install_alpha(&rig.dirs);
        rig.open();
        let cases = [
            ('i', "already installed"),
            ('u', "already up to date"),
            ('r', "no previous version"),
            ('U', "Everything is up to date"),
        ];
        for (key, expected) in cases {
            rig.press(key);
            let notice = rig.screen.notice().unwrap();
            assert!(notice.contains(expected), "{key}: {notice}");
        }
        rig.press('j');
        assert_eq!(rig.screen.selected(), 1);
        for (key, expected) in [
            ('i', "no build of omega"),
            ('u', "not installed"),
            ('X', "nothing to remove"),
        ] {
            rig.press(key);
            let notice = rig.screen.notice().unwrap();
            assert!(notice.contains(expected), "{key}: {notice}");
        }
        assert!(!rig.screen.is_busy());
    }

    #[test]
    fn moves_closes_and_survives_tiny_terminals() {
        let mut rig = Rig::new(Wanted::default());
        rig.open();
        rig.press('G');
        assert_eq!(rig.screen.selected(), 1);
        rig.press('k');
        rig.press('k');
        assert_eq!(rig.screen.selected(), 0);
        rig.screen
            .handle_key_inner(KeyPress::new(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(rig.screen.selected(), 1);
        for (w, h) in [(1, 1), (8, 4), (20, 8), (19, 30)] {
            let mut grid = CellGrid::new(w, h);
            rig.screen.render_into_grid(&mut grid, &UiTheme::default());
        }
        rig.press('q');
        assert!(!rig.screen.is_open());
        let mut grid = CellGrid::new(110, 30);
        rig.screen.render_into_grid(&mut grid, &UiTheme::default());
        assert!((0..30).all(|r| grid.row_text(r).trim().is_empty()));
    }

    fn run_git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    #[test]
    fn plugins_install_update_remove_and_roll_back_like_other_packages() {
        let repo_dir = tempfile::tempdir().unwrap();
        let repo = repo_dir.path();
        run_git(repo, &["init", "--quiet"]);
        std::fs::write(repo.join("README"), "one").unwrap();
        run_git(repo, &["add", "."]);
        run_git(repo, &["commit", "--quiet", "-m", "one"]);
        run_git(repo, &["tag", "v1.0.0"]);

        let wanted = Wanted {
            plugins: vec![ruvi_core::packages::plugins::PluginSpec {
                name: "toy".to_owned(),
                url: repo.display().to_string(),
                version: Some("1".to_owned()),
                rev: None,
                ..Default::default()
            }],
            ..Wanted::default()
        };
        let mut rig = Rig::new(wanted);
        rig.open();
        assert_eq!(rig.names(), ["alpha", "omega", "toy"]);
        assert_eq!(rig.state_of("toy"), State::Available);
        let text = rig.text();
        assert!(text.contains("plugin"), "{text}");

        rig.press('G');
        rig.press('i');
        rig.wait_idle();
        assert_eq!(rig.state_of("toy"), State::Installed);
        let notice = rig.screen.notice().unwrap();
        assert!(
            notice.contains("toy") && notice.contains("1.0.0"),
            "{notice}"
        );
        assert_eq!(*rig.changed.lock().unwrap(), [Kind::Plugin]);

        // A newer release inside the requirement is picked up by `u`.
        std::fs::write(repo.join("README"), "two").unwrap();
        run_git(repo, &["commit", "--quiet", "-am", "two"]);
        run_git(repo, &["tag", "v1.1.0"]);
        rig.press('u');
        rig.wait_idle();
        let toy = rig.screen.entries().pop().unwrap();
        assert_eq!(toy.installed.as_deref(), Some("1.1.0"));
        assert!(toy.previous);

        rig.press('r');
        rig.wait_idle();
        let toy = rig.screen.entries().pop().unwrap();
        assert_eq!(toy.installed.as_deref(), Some("1.0.0"));

        rig.press('X');
        rig.wait_idle();
        assert_eq!(rig.state_of("toy"), State::Available);
        let notice = rig.screen.notice().unwrap();
        assert!(notice.contains("[[plugin]]"), "{notice}");
    }

    #[test]
    fn an_installed_plugin_missing_from_config_is_labelled_and_not_reinstallable() {
        let mut rig = Rig::new(Wanted::default());
        let pkg = rig.dirs.plugins.join("old");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(
            pkg.join("installed.toml"),
            format!(
                "format = 1\nname = \"old\"\nurl = \"https://example.invalid/old\"\nrev = \"{}\"\n",
                "e".repeat(40)
            ),
        )
        .unwrap();
        rig.open();
        assert_eq!(rig.state_of("old"), State::Unlisted);
        assert!(rig.text().contains("not in config"));
        rig.press('G');
        rig.press('i');
        let notice = rig.screen.notice().unwrap();
        assert!(notice.contains("[[plugin]]"), "{notice}");
        rig.press('u');
        let notice = rig.screen.notice().unwrap();
        assert!(notice.contains("nothing to update"), "{notice}");
    }
}
