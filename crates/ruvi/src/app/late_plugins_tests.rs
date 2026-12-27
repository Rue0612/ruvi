//! Plugins the background sync installs after startup (decision 0019): on
//! the first start `ruvi-home` arrives after Frame 1, and its home screen
//! must still show, unless the user already started working.

use super::*;

/// The editor as Ruvi starts without a file: one blank buffer.
fn blank_editor() -> EditorState {
    let mut editor = EditorState::new();
    editor.open_text("", None);
    editor
}

/// Waiting for the home ends the moment the user works, exactly like a
/// home on screen goes away, so a late plugin never covers their text.
#[test]
fn waiting_for_the_home_ends_when_the_user_works() {
    let mut loader = PluginLoader::new(PathBuf::new(), &mpsc::sync_channel(1).0);
    let modal = ModalEngine::new();
    loader.wait_for_home(Some("home"), None);
    loader.note_work(&blank_editor(), &modal);
    assert!(
        loader.waits_for_home(),
        "a blank buffer in Normal mode is not work"
    );

    let mut editor = blank_editor();
    editor.open_text("typed", None);
    loader.note_work(&editor, &modal);
    assert!(!loader.waits_for_home());
}

/// No home asked (a file on the command line, `home = ""`): nothing waits.
#[test]
fn nothing_waits_without_a_home() {
    let mut loader = PluginLoader::new(PathBuf::new(), &mpsc::sync_channel(1).0);
    loader.wait_for_home(None, None);
    assert!(!loader.waits_for_home());
}

/// `~/.bashrc` or a `~/.git` of dotfiles must not hand the whole home to
/// plugins as their project; a project inside the home is one as before.
#[test]
fn the_home_directory_is_never_a_plugins_project() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("user");
    let project = home.join("code/app");
    std::fs::create_dir_all(&project).unwrap();
    for root in [&home, &home.join("code/.."), tmp.path()] {
        assert_eq!(plugin_root(root.to_path_buf(), Some(&home)), None);
    }
    assert_eq!(
        plugin_root(project.clone(), Some(&home)),
        Some(project.clone())
    );
    assert_eq!(plugin_root(project.clone(), None), Some(project));
}

#[cfg(unix)]
mod with_a_real_plugin {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::external_plugins::home_e2e_tests::{install_home_fixture, test_views};

    /// How long to wait for the plugin's answer.
    const PATIENCE: Duration = Duration::from_secs(10);
    /// How often to poll the plugin.
    const POLL: Duration = Duration::from_millis(10);

    #[expect(
        clippy::unnecessary_wraps,
        reason = "has the signature of external_plugins::sandbox_launcher"
    )]
    const fn no_sandbox() -> Result<Option<SandboxLauncher>, String> {
        Ok(None)
    }

    /// Services as after a first start: plugins listed, none installed yet,
    /// and Ruvi waiting to show the home of `home`.
    fn first_start(tmp: &tempfile::TempDir) -> RuntimeServices {
        let paths = XdgPaths::from_dirs(
            tmp.path().join("config"),
            tmp.path().join("data"),
            tmp.path().join("state"),
        );
        let mut services = RuntimeServices::bare(PluginHost::new());
        services.xdg_paths = Some(paths);
        services.late_plugins =
            PluginLoader::new(tmp.path().to_path_buf(), &mpsc::sync_channel(1).0);
        services.late_plugins.sandbox = no_sandbox;
        services.late_plugins.wait_for_home(Some("home"), None);
        services
    }

    /// Serves the plugin's calls until it says `want` or patience ends.
    fn wait_for(services: &mut RuntimeServices, editor: &mut EditorState, want: &str) -> bool {
        let mut modal = ModalEngine::new();
        let mut views = test_views();
        let externals = services.externals.as_mut().expect("plugins loaded");
        let deadline = Instant::now() + PATIENCE;
        while Instant::now() < deadline {
            let update = externals.poll(editor, &modal);
            let mut messages: Vec<String> = update.messages.into_iter().map(|m| m.text).collect();
            messages.extend(
                externals
                    .serve_ui(update.ui_calls, &mut views, &mut modal)
                    .into_iter()
                    .map(|m| m.text),
            );
            if messages.iter().any(|m| m == want) {
                return true;
            }
            std::thread::sleep(POLL);
        }
        false
    }

    /// The first start: the sync installs the home plugin after Frame 1 and
    /// the user has not done anything, so the plugin is loaded and asked for
    /// the home right away, without a second start.
    #[test]
    fn a_home_installed_after_startup_shows() {
        let tmp = tempfile::tempdir().unwrap();
        let mut services = first_start(&tmp);
        let config = install_home_fixture(services.xdg_paths.as_ref().unwrap());
        let mut editor = blank_editor();
        let mut modal = ModalEngine::new();

        assert!(plugins_installed(
            &["home".to_owned()],
            &editor,
            &mut modal,
            &config,
            &mut services
        ));
        assert!(!services.late_plugins.waits_for_home());
        assert!(wait_for(&mut services, &mut editor, "home: shown"));
        let externals = services.externals.as_mut().unwrap();
        assert_eq!(externals.plugin_ui().home.owner(), Some("home"));
        externals.shutdown();
    }

    /// The user typed before the download finished: the plugin is loaded
    /// (its commands work) but the home stays away.
    #[test]
    fn a_home_installed_after_the_user_worked_stays_away() {
        let tmp = tempfile::tempdir().unwrap();
        let mut services = first_start(&tmp);
        let config = install_home_fixture(services.xdg_paths.as_ref().unwrap());
        let mut editor = blank_editor();
        editor.open_text("typed", None);
        let mut modal = ModalEngine::new();

        plugins_installed(
            &["home".to_owned()],
            &editor,
            &mut modal,
            &config,
            &mut services,
        );
        let externals = services.externals.as_mut().expect("plugin loaded");
        assert!(externals.declares("home"));
        assert_eq!(externals.plugin_ui().home.owner(), None);
        externals.shutdown();
    }

    /// Plugins were already running at startup: the new one is added to
    /// them, once, and the home is asked for.
    #[test]
    fn a_plugin_installed_late_joins_the_running_ones() {
        let tmp = tempfile::tempdir().unwrap();
        let services = first_start(&tmp);
        let paths = services.xdg_paths.clone().unwrap();
        let config = install_home_fixture(&paths);
        let without_home = RuviConfig::default();
        let (loaded, _) = services.late_plugins.load(&without_home, &paths);
        assert!(loaded.is_none(), "nothing listed, nothing loaded");
        let (mut externals, _) = services.late_plugins.load(&config, &paths);
        let ext = externals.as_mut().unwrap();
        let (again, _) = ext.add_installed(&config, &paths, None, None, Some(&["home".to_owned()]));
        assert_eq!(
            again,
            [] as [String; 0],
            "a registered plugin is not added twice"
        );
        ext.shutdown();
    }
}
