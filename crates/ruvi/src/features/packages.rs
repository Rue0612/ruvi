//! The `:packages` screen: install, update, remove and roll back tree-sitter
//! grammars, language servers and `[plugin.<name>]` plugins without leaving the editor.
//!
//! A rounded float lists every package the catalogs know and every package
//! that is installed, with where it stands (installed, update available, not
//! installed, found in `$PATH`, ...). The list is a read-only snapshot
//! ([`ruvi_core::packages::status`]); every change goes through the same
//! [`Manager`] the command line uses, on a worker thread, so the editor never
//! blocks and two Ruvi instances never change packages at once.
//!
//! Nothing runs until `:packages` is used: the plugin is created on the first
//! `packages.open` command and reads the disk only then.
//!
//! Keys: `j`/`k` or `<Down>`/`<Up>` move, `i` installs, `u` updates, `U`
//! updates everything outdated, `X` removes (with confirmation), `r` rolls
//! back to the previous version, `/` filters, `q`/`<Esc>` closes.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;

use ruvi_core::packages::manager::{Dirs, Kind, Manager, Outcome, Report, Wanted};
use ruvi_core::packages::status::{self, Entry, State};
use ruvi_core::packages::{Catalog, PackageError, servers::ServerCatalog};
use ruvi_modal::{CommandId, KeyCode, KeyPress};
use ruvi_protocols::lsp::progress::{ProgressEvent, ProgressKind};
use ruvi_tui::ui::{CellGrid, MouseButton, MouseEvent, MouseKind, UiTheme};

use crate::config::XdgPaths;
use crate::packages::{PROGRESS_GROUP, capitalize};
use crate::plugin::{LoadOn, Plugin, PluginContext, PluginSpec};
use crate::service::Services;

#[path = "packages_mouse.rs"]
mod mouse;
#[path = "packages_render.rs"]
mod render;

use render::kind_label;

/// Name of the plugin.
pub const PLUGIN_NAME: &str = "packages";
/// Command that opens the screen (`:packages`).
pub const OPEN_COMMAND: &str = "packages.open";
/// Rows moved per mouse wheel notch.
const WHEEL_ROWS: usize = 3;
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
pub fn plugin_spec(paths: XdgPaths, wanted: Wanted, hooks: Hooks) -> PluginSpec {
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
        factory: Box::new(move || Box::new(Packages::new(dirs, services, wanted, catalogs, hooks))),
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

    /// Initial `(title, message, percentage)` for the shared progress overlay.
    fn progress_begin(&self) -> (String, Option<String>, Option<u32>) {
        match self {
            Self::Install(kind, n) => (n.clone(), Some(format!("installing {kind}")), None),
            Self::Update(kind, n) => (n.clone(), Some(format!("updating {kind}")), None),
            Self::UpdateOutdated(list) => (
                "update".to_owned(),
                Some(format!("0/{}", list.len())),
                Some(0),
            ),
            Self::Remove(kind, n) => (n.clone(), Some(format!("removing {kind}")), None),
            Self::Rollback(kind, n) => (n.clone(), Some(format!("rolling back {kind}")), None),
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
    /// `true` once the first snapshot has finished loading.
    loaded: bool,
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

/// The built-in `:packages` screen.
pub struct Packages {
    env: Arc<Env>,
    shared: Arc<Mutex<Shared>>,
    open: bool,
    selected: usize,
    list: mouse::ListArea,
    /// Pending inline confirmation for `X` removal.
    confirm_remove: Option<(Kind, String)>,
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
            confirm_remove: None,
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
        self.confirm_remove = None;
        self.filter.clear();
        self.filtering = false;
        self.refresh();
    }

    /// Hides the screen. A running job keeps going, and what it says at its
    /// end shows the next time the screen opens.
    pub fn close(&mut self) {
        self.open = false;
        self.clear_notice();
        self.confirm_remove = None;
        self.filtering = false;
    }

    /// Re-reads the package state on a worker thread.
    fn refresh(&self) {
        let (env, shared) = (Arc::clone(&self.env), Arc::clone(&self.shared));
        let spawned = thread::Builder::new()
            .name("ruvi-packages-list".to_owned())
            .spawn(move || {
                let entries = read_entries(&env);
                {
                    let mut s = lock(&shared);
                    s.entries = entries;
                    s.loaded = true;
                }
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

    fn visible_indices(&self, shared: &Shared) -> Vec<usize> {
        if self.filter.is_empty() {
            return (0..shared.entries.len()).collect();
        }
        shared
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                let failed = shared.failures.contains_key(&(e.kind, e.name.clone()));
                matches_filter(e, failed, &self.filter)
            })
            .map(|(i, _)| i)
            .collect()
    }

    fn visible_len(&self) -> usize {
        let shared = lock(&self.shared);
        self.visible_indices(&shared).len()
    }

    fn clamp_selection(&mut self) {
        let len = self.visible_len();
        if len == 0 {
            self.selected = 0;
            self.list.scroll.set(0);
        } else {
            self.selected = self.selected.min(len - 1);
        }
    }

    fn move_selection(&mut self, delta: isize) {
        let len = self.visible_len();
        if len == 0 {
            self.selected = 0;
            return;
        }
        self.selected = self.selected.saturating_add_signed(delta).min(len - 1);
    }

    fn selected_entry(&self) -> Option<Entry> {
        let shared = lock(&self.shared);
        let visible = self.visible_indices(&shared);
        let &idx = visible.get(self.selected.min(visible.len().saturating_sub(1)))?;
        shared.entries.get(idx).cloned()
    }

    fn clear_notice(&self) {
        lock(&self.shared).notice = None;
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
                self.set_notice(Notice::info(format!("{} is already up to date.", e.name)));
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

    fn remove_selected(&mut self) {
        let Some(e) = self.selected_entry() else {
            return;
        };
        if !e.is_installed() {
            self.set_notice(Notice::error(format!(
                "{} is not installed by Ruvi, so there is nothing to remove.",
                e.name
            )));
            return;
        }
        let running = lock(&self.shared).busy.clone();
        if let Some(running) = running {
            self.set_notice(Notice::error(format!(
                "Busy, {running} Wait for it to finish."
            )));
            return;
        }
        self.clear_notice();
        self.confirm_remove = Some((e.kind, e.name));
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

    fn handle_confirm_key(&mut self, key: KeyPress) {
        let ctrl = key.modifiers.ctrl;
        match key.code {
            KeyCode::Char('y' | 'Y') if !ctrl && !key.modifiers.alt => {
                if let Some((kind, name)) = self.confirm_remove.take() {
                    self.start(Job::Remove(kind, name));
                }
            }
            KeyCode::Char('n' | 'N') if !ctrl && !key.modifiers.alt => {
                self.confirm_remove = None;
            }
            KeyCode::Enter | KeyCode::Esc => {
                self.confirm_remove = None;
            }
            KeyCode::Char('c') if ctrl => {
                self.confirm_remove = None;
            }
            _ => {}
        }
    }

    fn handle_filter_key(&mut self, key: KeyPress) {
        let ctrl = key.modifiers.ctrl;
        match key.code {
            KeyCode::Esc => {
                self.filtering = false;
                self.filter.clear();
                self.clamp_selection();
            }
            KeyCode::Char('c') if ctrl => {
                self.filtering = false;
                self.filter.clear();
                self.clamp_selection();
            }
            KeyCode::Enter => {
                self.filtering = false;
            }
            KeyCode::Backspace => {
                self.filter.pop();
                self.clamp_selection();
            }
            KeyCode::Down => self.move_selection(1),
            KeyCode::Up => self.move_selection(-1),
            KeyCode::Char('n' | 'j') if ctrl => self.move_selection(1),
            KeyCode::Char('p' | 'k') if ctrl => self.move_selection(-1),
            KeyCode::Char(c) if !ctrl && !key.modifiers.alt => {
                self.filter.push(c);
                self.clamp_selection();
            }
            _ => {}
        }
    }

    fn handle_key_inner(&mut self, key: KeyPress) {
        if self.confirm_remove.is_some() {
            self.handle_confirm_key(key);
            return;
        }
        if self.filtering {
            self.handle_filter_key(key);
            return;
        }
        let ctrl = key.modifiers.ctrl;
        match key.code {
            KeyCode::Esc => {
                if !self.filter.is_empty() {
                    self.filter.clear();
                    self.clamp_selection();
                } else if lock(&self.shared).notice.is_some() {
                    self.clear_notice();
                } else {
                    self.close();
                }
            }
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
            KeyCode::Char('G') => self.selected = self.visible_len().saturating_sub(1),
            KeyCode::Char('/') => {
                self.clear_notice();
                self.filtering = true;
            }
            KeyCode::Char('i') => {
                self.clear_notice();
                self.install_selected();
            }
            KeyCode::Char('u') => {
                self.clear_notice();
                self.update_selected();
            }
            KeyCode::Char('U') => {
                self.clear_notice();
                self.update_all();
            }
            KeyCode::Char('X') => {
                self.remove_selected();
            }
            KeyCode::Char('r') => {
                self.clear_notice();
                self.rollback_selected();
            }
            _ => {}
        }
    }
}

fn matches_filter(entry: &Entry, failed: bool, query: &str) -> bool {
    let name = entry.name.to_lowercase();
    let kind = kind_label(entry.kind);
    let status = if failed {
        "failed"
    } else {
        entry.status_label()
    }
    .to_lowercase();
    query.split_whitespace().all(|token| {
        let needle = token.to_lowercase();
        name.contains(&needle) || kind.contains(&needle) || status.contains(&needle)
    })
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

fn emit_progress(hooks: &Hooks, kind: ProgressKind) {
    (hooks.on_progress)(ProgressEvent {
        server: PROGRESS_GROUP.to_owned(),
        token: JOB_TOKEN.to_owned(),
        kind,
    });
}

/// Runs `job`, then publishes the result and a fresh package list.
fn run_job(env: &Env, shared: &Mutex<Shared>, job: &Job) {
    let (title, message, percentage) = job.progress_begin();
    emit_progress(
        &env.hooks,
        ProgressKind::Begin {
            title,
            message,
            percentage,
        },
    );
    let result = execute(env, job);
    let end_message = match &result {
        Ok(report) if report.failed() => Some("Completed with errors".to_owned()),
        Ok(_) => None,
        Err(_) => Some("Failed".to_owned()),
    };
    emit_progress(
        &env.hooks,
        ProgressKind::End {
            message: end_message,
        },
    );
    let entries = read_entries(env);
    let (mut notice, failures, changed) = summarize(job, &result, &env.wanted);
    if let (Job::Remove(Kind::Plugin, name), false) = (job, notice.error) {
        notice.text.extend(env.services.kept_data(name));
    }
    {
        let mut s = lock(shared);
        s.entries = entries;
        s.loaded = true;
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
        Job::Remove(kind, name) => {
            let names = std::slice::from_ref(name);
            env.services.remove(&manager, *kind, names)
        }
        Job::Rollback(kind, name) => manager.rollback(*kind, std::slice::from_ref(name)),
        Job::UpdateOutdated(list) => {
            let mut report = Report::default();
            let total = list.len();
            let mut done = 0usize;
            for kind in [Kind::Server, Kind::Grammar, Kind::Plugin] {
                for (_, name) in list.iter().filter(|(k, _)| *k == kind) {
                    let pct = u32::try_from(done.saturating_mul(100) / total.max(1)).ok();
                    done += 1;
                    emit_progress(
                        &env.hooks,
                        ProgressKind::Report {
                            message: Some(format!("{done}/{total}: {name}")),
                            percentage: pct,
                        },
                    );
                    report
                        .changes
                        .extend(manager.update(kind, std::slice::from_ref(name))?.changes);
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
                "{name} is a [plugin.<name>] table in config.toml, so Ruvi installs it again at the next start"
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
        // Plugins are declared by `[plugin.<name>]` tables, not by a name list.
        Kind::Plugin => return wanted.plugins.iter().any(|p| p.name == name),
    };
    list.iter().any(|n| n == name)
}

/// Where a package that is installed but unlisted would have to be listed.
const fn unlisted_where(kind: Kind) -> &'static str {
    match kind {
        Kind::Plugin => "config.toml as a [plugin.<name>] table",
        Kind::Grammar | Kind::Server => "the catalog",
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

    fn handle_key(&mut self, key: KeyPress, _cx: &mut PluginContext<'_>) {
        self.handle_key_inner(key);
    }

    fn handle_mouse(&mut self, mouse: MouseEvent, _cx: &mut PluginContext<'_>) -> bool {
        match mouse.kind {
            MouseKind::ScrollDown => self.move_selection(WHEEL_ROWS.cast_signed()),
            MouseKind::ScrollUp => self.move_selection(-WHEEL_ROWS.cast_signed()),
            MouseKind::Down(MouseButton::Left) => return self.click(mouse),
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

    pub(super) struct Rig {
        _tmp: tempfile::TempDir,
        pub(super) dirs: Dirs,
        pub(super) screen: Packages,
        wakes: Arc<AtomicUsize>,
        changed: Arc<Mutex<Vec<Kind>>>,
        pub(super) progress: Arc<Mutex<Vec<ProgressEvent>>>,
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
        pub(super) fn new(wanted: Wanted) -> Self {
            Self::with_catalogs(wanted, CATALOG)
        }

        pub(super) fn with_catalogs(wanted: Wanted, servers_toml: &'static str) -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let home = tmp.path().join("home");
            ruvi_core::persistence::create_private_dir(&home).unwrap();
            let dirs = dirs(&home);
            let wakes = Arc::new(AtomicUsize::new(0));
            let changed = Arc::new(Mutex::new(Vec::new()));
            let progress = Arc::new(Mutex::new(Vec::new()));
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
                on_progress: {
                    let progress = Arc::clone(&progress);
                    Arc::new(move |ev| progress.lock().unwrap().push(ev))
                },
            };
            let catalogs: Catalogs = Box::new(move || {
                (
                    Catalog::default(),
                    ServerCatalog::from_toml(servers_toml).unwrap(),
                )
            });
            let services = Services::new(XdgPaths::from_dirs(home.clone(), home.clone(), home));
            let screen = Packages::new(dirs.clone(), services, wanted, catalogs, hooks);
            Self {
                _tmp: tmp,
                dirs,
                screen,
                wakes,
                changed,
                progress,
            }
        }

        pub(super) fn wait_idle(&self) {
            let start = Instant::now();
            loop {
                let idle = {
                    let s = lock(&self.screen.shared);
                    s.busy.is_none() && s.loaded
                };
                if idle {
                    return;
                }
                assert!(start.elapsed() < Duration::from_secs(20), "timed out");
                thread::sleep(Duration::from_millis(5));
            }
        }

        pub(super) fn open(&mut self) {
            self.screen.open();
            self.wait_idle();
        }

        pub(super) fn press(&mut self, ch: char) {
            self.screen.handle_key_inner(KeyPress::char(ch));
        }

        fn names(&self) -> Vec<String> {
            self.screen.entries().into_iter().map(|e| e.name).collect()
        }

        pub(super) fn state_of(&self, name: &str) -> State {
            self.screen
                .entries()
                .into_iter()
                .find(|e| e.name == name)
                .unwrap()
                .state
        }

        pub(super) fn text(&self) -> String {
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
            on_progress: Arc::new(|_| {}),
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
        rig.press('y');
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
        rig.press('y');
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
        assert_eq!(changed, [] as [_; 0]);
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
        rig.press('y');
        rig.wait_idle();
        let notice = rig.screen.notice().unwrap();
        assert!(notice.contains("Another Ruvi"), "{notice}");
        assert_eq!(rig.state_of("alpha"), State::Installed);
        drop(held);
        rig.press('X');
        rig.press('y');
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
        rig.press('y');
        rig.wait_idle();
        assert_eq!(rig.state_of("toy"), State::Available);
        let notice = rig.screen.notice().unwrap();
        assert!(notice.contains("[plugin.<name>]"), "{notice}");
    }
}

#[cfg(test)]
#[path = "packages_job_tests.rs"]
mod job_tests;

#[cfg(test)]
#[path = "packages_render_tests.rs"]
mod render_tests;
