//! Plugins that arrive after startup (decision 0019).
//!
//! The package sync runs in the background after Frame 1 and installs what
//! `config.toml` lists but is missing. On the very first start that is
//! every plugin of the shipped config, `ruvi-home` included. When the sync
//! installed plugins, the event loop gets [`AppEvent::PluginsInstalled`];
//! [`plugins_installed`] registers them like the ones found at startup and,
//! when the user has not started working yet, asks the `home` plugin for the
//! home screen. So the home shows on the first start too, as soon as its
//! plugin is on disk, and Frame 1 never waits for the network.

use std::path::Path;

use ruvi_core::project::holds_home;
use ruvi_core::sandbox::{ProjectRoot, SandboxLauncher};

use crate::*;

/// What loading plugins needs, kept for the plugins that arrive late.
pub(crate) struct PluginLoader {
    /// The project root the plugins resolve paths against; `None` when Ruvi
    /// is open in the home directory, which is never a plugin's project.
    root: Option<PathBuf>,
    /// Whether `root` was named from the shell's working directory.
    from_shell_dir: bool,
    /// Wakes the event loop when a plugin has news.
    wake: Arc<dyn Fn() + Send + Sync>,
    /// Tells the event loop that `packages/run` changed packages.
    on_packages_changed: external_plugins::packages::OnChanged,
    /// The `home` plugin to ask for the home screen once it is installed,
    /// until the user starts working.
    waiting_home: Option<String>,
    /// Last known terminal size `(cols, rows)` for late-installed home plugins.
    term_size: Option<(u16, u16)>,
    /// How plugins are started ([`external_plugins::sandbox_launcher`]).
    sandbox: SandboxFn,
}

/// The project a plugin gets when Ruvi is open in `root`.
fn plugin_root(root: PathBuf, home: Option<&Path>) -> Option<PathBuf> {
    let is_project = home.is_none_or(|home| !holds_home(&root, home));
    is_project.then_some(root)
}

/// Finds how to start plugins in their sandbox.
type SandboxFn = fn() -> Result<Option<SandboxLauncher>, String>;

impl PluginLoader {
    /// A loader for plugins of the project at `root` that wakes the event
    /// loop through `wake_tx`.
    pub(crate) fn new(root: PathBuf, wake_tx: &mpsc::SyncSender<AppEvent>) -> Self {
        let tx = wake_tx.clone();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = tx.try_send(AppEvent::Redraw);
        });
        let changed_tx = wake_tx.clone();
        let on_packages_changed: external_plugins::packages::OnChanged = Arc::new(move |kind| {
            let _ = changed_tx.try_send(app::package_events::packages_changed_event(kind));
        });
        Self {
            root: plugin_root(root, etcetera::home_dir().ok().as_deref()),
            from_shell_dir: false,
            wake,
            on_packages_changed,
            waiting_home: None,
            term_size: None,
            sandbox: external_plugins::sandbox_launcher,
        }
    }

    /// Notes that the project was named from the shell's working directory
    /// ([`ProjectRoot::opened_from`]).
    pub(crate) const fn named_from_shell_dir(&mut self) {
        self.from_shell_dir = true;
    }

    /// The project, with the way the user took there.
    fn project(&self) -> Option<ProjectRoot> {
        /// Set by shells: the working directory with the links the user typed.
        const SHELL_DIR_VAR: &str = "PWD";
        let project = ProjectRoot::new(self.root.as_deref()?);
        Some(match std::env::var_os(SHELL_DIR_VAR) {
            Some(dir) => project.opened_from(Path::new(&dir), self.from_shell_dir),
            None => project,
        })
    }

    /// Updates the terminal size remembered for a late-installed home plugin.
    pub(crate) const fn set_term_size(&mut self, cols: u16, rows: u16) {
        self.term_size = Some((cols, rows));
    }

    /// Reads the installed plugins `config` lists ([`Externals::load`]) in
    /// their sandbox. Returns `None` when there is nothing to run, and
    /// messages about the plugins it skipped.
    ///
    /// [`Externals::load`]: external_plugins::Externals::load
    pub(crate) fn load(
        &self,
        config: &RuviConfig,
        paths: &XdgPaths,
    ) -> (Option<external_plugins::Externals>, Vec<String>) {
        match (self.sandbox)() {
            Ok(sandbox) => external_plugins::Externals::load(
                config,
                paths,
                self.project(),
                sandbox.as_ref(),
                Arc::clone(&self.wake),
                Arc::clone(&self.on_packages_changed),
            ),
            // Never fall back to running plugins without their sandbox.
            Err(err) => (None, vec![format!("Plugins are off: {err}")]),
        }
    }

    /// The folder of the project; `None` in the home directory.
    pub(crate) fn folder(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// Remembers to ask `home` for the home screen when its plugin arrives:
    /// Ruvi started without a file and the plugin is not installed yet.
    pub(crate) fn wait_for_home(
        &mut self,
        home: Option<&str>,
        externals: Option<&external_plugins::Externals>,
    ) {
        self.waiting_home = home
            .filter(|plugin| !externals.is_some_and(|e| e.declares(plugin)))
            .map(str::to_owned);
    }

    /// Forgets the home for good once the user works: the same moments that
    /// dismiss a home on screen (a file, a text change, Insert mode).
    pub(crate) fn note_work(&mut self, editor: &EditorState, modal: &ModalEngine) {
        if app::plugin_ui::is_working(editor, modal) {
            self.waiting_home = None;
        }
    }

    /// Whether a home plugin is still awaited.
    #[cfg(test)]
    pub(crate) const fn waits_for_home(&self) -> bool {
        self.waiting_home.is_some()
    }
}

/// Keeps `ext`, the first in this session, and gives it back.
fn adopt<'a>(
    mut ext: external_plugins::Externals,
    config: &RuviConfig,
    services: &'a mut RuntimeServices,
) -> &'a mut external_plugins::Externals {
    if let Some(tables) = &services.config_reload.latest_sites {
        ext.set_sites(tables);
    }
    ext.plugin_ui_mut()
        .set_manifest_event_tx(services.event_tx.clone());
    let sizes = plugin_views::ViewSizes::from(&config.plugin_host);
    services.plugins.register(plugin_views::plugin_spec(sizes));
    services.externals.insert(ext)
}

/// Makes sure that there is a place for maps when no plugin runs. Ruvi shows
/// its own there too (decision 0090).
pub(crate) fn without_plugins(config: &RuviConfig, services: &mut RuntimeServices) {
    if services.externals.is_some() {
        return;
    }
    let Some(paths) = services.xdg_paths.clone() else {
        return;
    };
    let loader = &services.late_plugins;
    let ext = external_plugins::Externals::empty(
        config,
        &paths,
        (loader.project(), false),
        Arc::clone(&loader.wake),
        Arc::clone(&loader.on_packages_changed),
    );
    let _ = adopt(ext, config, services);
}

/// The background sync installed the plugins `names`: registers them, binds
/// their commands and keys, starts the ones that ask for it and, when the
/// user has not started working, shows the home screen. Returns whether the
/// screen needs a redraw.
pub(crate) fn plugins_installed(
    names: &[String],
    editor: &EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    services: &mut RuntimeServices,
) -> bool {
    services.late_plugins.note_work(editor, modal);
    let Some(paths) = services.xdg_paths.clone() else {
        return false;
    };
    let mut warnings = Vec::new();
    if let Some(ext) = services.externals.as_mut() {
        match (services.late_plugins.sandbox)() {
            Ok(sandbox) => {
                let (added, skipped) =
                    ext.add_installed(config, &paths, sandbox.as_ref(), Some(names));
                warnings = skipped;
                warnings.extend(ext.bind_plugins(modal, &added));
                ext.start_added(&added);
            }
            Err(err) => warnings.push(format!("Plugins are off: {err}")),
        }
    } else {
        let (loaded, skipped) = services.late_plugins.load(config, &paths);
        warnings = skipped;
        if let Some(ext) = loaded {
            let term_size = services.late_plugins.term_size;
            let ext = adopt(ext, config, services);
            warnings.extend(ext.bind(modal));
            ext.start_startup_plugins(None, term_size);
        }
    }
    if let Some(ext) = services.externals.as_mut()
        && let Some(home) = services.late_plugins.waiting_home.as_deref()
        && ext.show_home_late(home, services.late_plugins.term_size)
    {
        services.late_plugins.waiting_home = None;
    }
    if let Some(first) = warnings.first() {
        log::warn!("{}", warnings.join("; "));
        modal.set_status_message(Some(first.clone()));
    }
    true
}

#[cfg(test)]
#[path = "late_plugins_tests.rs"]
mod tests;
