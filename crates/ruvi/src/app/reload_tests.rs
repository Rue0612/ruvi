//! Tests for the `config.toml` hot reload.

use super::*;
use ruvi_modal::{Action, KeyScope, KeySequence, Mode};

fn config(toml: &str) -> RuviConfig {
    toml::from_str(toml).unwrap()
}

/// Options that need a process or a plugin restart keep the running value and are named,
/// so the editor never ends up half-configured (a flag says one thing, the plugin another).
#[test]
fn restart_only_options_keep_their_running_value() {
    let old = config("lsp = true\nfile_tree = true\nscrolloff = 3\n");
    let mut new = config("lsp = false\nfile_tree = false\nscrolloff = 9\n");
    let (pinned, newly_allowed) = pin_running(&mut new, &old);
    assert_eq!(pinned, ["file_tree", "lsp"]);
    assert_eq!(newly_allowed, Vec::<String>::new());
    assert!(new.lsp && new.file_tree, "pinned to the running values");
    assert_eq!(new.scrolloff, 9, "a live option is not pinned");
}

/// A reload that changes only live options reports nothing to restart.
#[test]
fn live_options_pin_nothing() {
    let old = config("number = true\n");
    let mut new = config("number = false\ntabstop = 2\n");
    let (pinned, newly_allowed) = pin_running(&mut new, &old);
    assert_eq!(pinned, [] as [&str; 0]);
    assert_eq!(newly_allowed, Vec::<String>::new());
    assert!(!new.number);
}

/// Enabling `allow_unsandboxed = true` on a declared plugin is accepted on
/// hot-reload without requiring a restart, while other plugin edits stay pinned.
#[test]
fn enabling_allow_unsandboxed_is_accepted_on_hot_reload() {
    let old = config(
        r#"
[plugin.ruvi-home]
url = "https://github.com/Rue0612/ruvi-home"
version = "0.1"
allow = ["ui"]
"#,
    );
    let mut new = config(
        r#"
[plugin.ruvi-home]
url = "https://github.com/Rue0612/ruvi-home"
version = "0.1"
allow = ["ui"]
allow_unsandboxed = true
"#,
    );
    let (pinned, newly_allowed) = pin_running(&mut new, &old);
    assert_eq!(pinned, [] as [&str; 0]);
    assert_eq!(newly_allowed, ["ruvi-home"]);
    assert!(new.plugin["ruvi-home"].allow_unsandboxed);

    // Turning allow_unsandboxed back off or changing another field stays pinned.
    let mut reverted = old.clone();
    let (pinned_off, newly_allowed_off) = pin_running(&mut reverted, &new);
    assert_eq!(pinned_off, ["plugin"]);
    assert_eq!(newly_allowed_off, Vec::<String>::new());
    assert!(reverted.plugin["ruvi-home"].allow_unsandboxed);
}

/// The message line names the problem when there is one, else says it worked,
/// and always lists what waits for a restart.
#[test]
fn message_prefers_a_problem_and_lists_pinned_options() {
    assert_eq!(message(None, None, &[]), RELOADED_MESSAGE);
    assert_eq!(
        message(
            Some("config.toml:1:1: bad".into()),
            Some("keys".into()),
            &[]
        ),
        "config.toml:1:1: bad"
    );
    assert_eq!(message(None, Some("keys".into()), &[]), "keys");
    assert_eq!(
        message(None, None, &["lsp", "plugin"]),
        "config.toml reloaded (restart to apply: lsp, plugin)"
    );
}

fn normal_key(modal: &ModalEngine, keys: &str) -> Option<Action> {
    let registry = modal.registry();
    let seq = KeySequence::parse_with(keys, registry.leaders()).unwrap();
    registry.resolve_exact(&[KeyScope::Global(Mode::Normal)], seq.as_slice())
}

/// A key removed from `[keymaps]` goes back to what it was before the user's keys, and a
/// key added by the new file works: the reload starts from the baseline, not from the
/// registry the previous config left behind.
#[test]
fn keymaps_are_rebuilt_from_the_baseline() {
    let mut modal = ModalEngine::new();
    let baseline = modal.registry().clone();
    let first = config("[keymaps.normal]\n\"<leader>zz\" = \"wrap.toggle\"\n");
    assert_eq!(
        reapply_keymaps(&first, &mut modal, &baseline, None, None),
        None
    );
    assert!(
        normal_key(&modal, "<leader>zz").is_some(),
        "the user's key is bound"
    );

    let second = config("[keymaps.normal]\n\"<leader>zy\" = \"wrap.toggle\"\n");
    assert_eq!(
        reapply_keymaps(&second, &mut modal, &baseline, None, None),
        None
    );
    assert!(
        normal_key(&modal, "<leader>zz").is_none(),
        "the removed key is gone"
    );
    assert!(
        normal_key(&modal, "<leader>zy").is_some(),
        "the new key is bound"
    );
}

/// A bad `[keymaps]` entry is reported (one line) and the other keys still apply.
#[test]
fn a_bad_key_is_reported_and_the_rest_apply() {
    let mut modal = ModalEngine::new();
    let baseline = modal.registry().clone();
    let cfg = config(
        "[keymaps.normal]\n\"<leader>zz\" = \"no.such.action\"\n\"<leader>zy\" = \"wrap.toggle\"\n",
    );
    let problem = reapply_keymaps(&cfg, &mut modal, &baseline, None, None).unwrap();
    assert!(problem.starts_with("config.toml: "), "{problem}");
    assert!(normal_key(&modal, "<leader>zy").is_some());
}

#[cfg(unix)]
#[test]
fn hot_reload_activates_newly_allowed_installed_plugin_without_restart() {
    use crate::external_plugins::home_e2e_tests::install_home_fixture;

    let tmp = tempfile::tempdir().unwrap();
    let paths = XdgPaths::from_dirs(
        tmp.path().join("config"),
        tmp.path().join("data"),
        tmp.path().join("state"),
    );
    let mut cfg = install_home_fixture(&paths);
    cfg.plugin.get_mut("home").unwrap().allow_unsandboxed = true;

    let mut services = RuntimeServices::bare(PluginHost::new());
    services.xdg_paths = Some(paths.clone());
    let mut editor = EditorState::new();
    editor.open_text("", None);
    let mut modal = ModalEngine::new();

    assert!(services.externals.is_none());
    activate_newly_allowed(
        &["home".to_owned()],
        &paths,
        &editor,
        &mut modal,
        &cfg,
        &mut services,
    );
    let externals = services
        .externals
        .as_mut()
        .expect("newly allowed plugin should load and register immediately");
    assert!(externals.declares("home"));
    externals.shutdown();
}

fn reload_harness(
    initial_toml: &str,
) -> (
    tempfile::TempDir,
    RuviConfig,
    EditorState,
    ModalEngine,
    RuntimeServices,
) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = XdgPaths::from_dirs(
        tmp.path().join("config"),
        tmp.path().join("data"),
        tmp.path().join("state"),
    );
    std::fs::create_dir_all(&paths.config_dir).unwrap();
    std::fs::write(paths.config_file(), initial_toml).unwrap();
    let (cfg, _) = RuviConfig::load_reporting(&paths);
    let mut services = RuntimeServices::bare(PluginHost::new());
    services.xdg_paths = Some(paths);
    let mut editor = EditorState::new();
    editor.open_text("", None);
    let modal = ModalEngine::new();
    (tmp, cfg, editor, modal, services)
}

/// Editing only a pinned option such as `lsp = false` returns `true` and
/// displays the `restart to apply` notice instead of staying silent.
#[test]
fn pinned_only_hot_reload_displays_restart_notice() {
    let (_tmp, mut cfg, mut editor, mut modal, mut services) =
        reload_harness("config_version = 6\nlsp = true\n");
    let config_file = services.xdg_paths.as_ref().unwrap().config_file();
    std::fs::write(&config_file, "config_version = 6\nlsp = false\n").unwrap();

    let changed = reload_config_with(&mut cfg, &mut editor, &mut modal, &mut services, || {});
    assert!(changed, "pinned-only edit must redraw and show notice");
    assert!(cfg.lsp, "running lsp value stays pinned");
    assert_eq!(
        modal.status_message(),
        Some("config.toml reloaded (restart to apply: lsp)")
    );
}

/// Switching to an uninstalled theme during hot-reload falls back to
/// the default theme and shows a single-line warning naming both.
#[test]
fn nonexistent_theme_on_hot_reload_shows_fallback_warning() {
    let (_tmp, mut cfg, mut editor, mut modal, mut services) =
        reload_harness("config_version = 6\ntheme = \"catppuccin-mocha\"\n");
    let config_file = services.xdg_paths.as_ref().unwrap().config_file();
    std::fs::write(
        &config_file,
        "config_version = 6\ntheme = \"nonexistent\"\n",
    )
    .unwrap();

    let mut invalidated = false;
    let changed = reload_config_with(&mut cfg, &mut editor, &mut modal, &mut services, || {
        invalidated = true;
    });
    assert!(changed);
    assert!(invalidated);
    let msg = modal.status_message().expect("theme fallback warning");
    assert!(msg.contains("nonexistent"), "{msg}");
    assert!(msg.contains(crate::theme::DEFAULT_THEME), "{msg}");
    assert!(!msg.contains('\n'), "{msg}");
}

/// Multiple config and theme warnings during hot-reload combine into one
/// message-bar line with `(+N more, see the log)`.
#[test]
fn multiple_warnings_on_hot_reload_combine_with_count() {
    let (_tmp, mut cfg, mut editor, mut modal, mut services) =
        reload_harness("config_version = 6\nscrolloff = 10\n");
    let config_file = services.xdg_paths.as_ref().unwrap().config_file();
    std::fs::write(
        &config_file,
        "config_version = 6\nscrolloff = 5\nscroll_off = 9\ntheme = \"nonexistent\"\n",
    )
    .unwrap();

    let changed = reload_config_with(&mut cfg, &mut editor, &mut modal, &mut services, || {});
    assert!(changed);
    assert_eq!(cfg.scrolloff, 5, "valid sibling key still applies");
    let msg = modal.status_message().expect("combined warning");
    assert!(msg.contains("scroll_off"), "{msg}");
    assert!(msg.contains("(+1 more, see the log)"), "{msg}");
    assert!(!msg.contains('\n'), "{msg}");
}

/// Why: `sites` must apply when the file is saved, with no restart notice, and
/// a removed table must close everything.
#[test]
fn saving_the_sites_applies_them_without_a_restart() {
    use std::sync::Arc;

    use ruvi_core::sandbox::SandboxLauncher;

    let rev = "0123456789012345678901234567890123456789";
    let table = |sites: &str| {
        format!(
            "config_version = 6\n[plugin.demo]\nurl = \"https://example.com/demo\"\n\
             rev = \"{rev}\"\n{sites}"
        )
    };
    let (_tmp, mut cfg, mut editor, mut modal, mut services) = reload_harness(&table(""));
    let paths = services.xdg_paths.clone().unwrap();
    let package = paths.plugins_dir().join("demo");
    std::fs::create_dir_all(package.join("source")).unwrap();
    std::fs::write(
        package.join("installed.toml"),
        format!(
            "format = 1\nname = \"demo\"\nurl = \"https://example.com/demo\"\nrev = \"{rev}\"\n"
        ),
    )
    .unwrap();
    std::fs::write(
        package.join("source/ruvi-plugin.toml"),
        "[plugin]\nname = \"demo\"\nversion = \"0.1.0\"\nprotocol = 1\n\
         [run]\ncommand = [\"demo\"]\n[permissions]\nsites = [\"api.example.com\"]\n",
    )
    .unwrap();
    let launcher = SandboxLauncher {
        bubblewrap: Some("/usr/bin/bwrap".into()),
        ..SandboxLauncher::default()
    };
    let (wake, changed) = (Arc::new(|| {}), Arc::new(|_| {}));
    let loaded = crate::external_plugins::Externals::load(
        &cfg,
        &paths,
        None,
        Some(&launcher),
        wake,
        changed,
    );
    services.externals = loaded.0;

    let mut save = |text: String, services: &mut RuntimeServices| {
        std::fs::write(paths.config_file(), text).unwrap();
        reload_config_with(&mut cfg, &mut editor, &mut modal, services, || {});
        let reached = services.externals.as_ref().unwrap().reaches("demo");
        (reached, modal.status_message().map(str::to_owned))
    };
    let said = Some("config.toml reloaded".to_owned());

    let allowed = table("sites = [\"api.example.com\"]\n");
    let (reached, message) = save(allowed.clone(), &mut services);
    assert_eq!(
        (reached, message),
        (vec!["api.example.com".to_owned()], said.clone())
    );
    // Back to what Ruvi started with.
    assert_eq!(save(table(""), &mut services), (Vec::new(), said));
    save(allowed, &mut services);
    let (reached, message) = save("config_version = 6\n".to_owned(), &mut services);
    assert!(reached.is_empty(), "a removed table allows nothing");
    assert!(message.unwrap().contains("restart to apply: plugin"));
}

fn quit_asks(modal: &mut ModalEngine, editor: &mut EditorState) -> bool {
    let quit = Action::RunEx(ruvi_modal::ExCommand::Quit);
    let _ = modal.execute_action(quit, editor);
    let asked = modal.save_question().is_some();
    if asked {
        let cancel = ruvi_modal::ExCommand::AnswerConfirm(ruvi_modal::ConfirmChoice::Cancel);
        let _ = modal.execute_action(Action::RunEx(cancel), editor);
    }
    asked
}

#[test]
fn the_confirm_option_applies_at_startup_and_on_reload() {
    let (_tmp, mut cfg, mut editor, mut modal, mut services) =
        reload_harness("config_version = 6\n");
    apply_live(&cfg, &mut editor, &mut modal);
    let _ = modal.execute_action(
        Action::EnterInsert(ruvi_modal::InsertPos::Before),
        &mut editor,
    );
    let _ = modal.execute_action(Action::InsertChar('x'), &mut editor);
    let _ = modal.execute_action(Action::ExitInsert, &mut editor);
    assert!(quit_asks(&mut modal, &mut editor), "on by default");

    let config_file = services.xdg_paths.as_ref().unwrap().config_file();
    std::fs::write(&config_file, "config_version = 6\nconfirm = false\n").unwrap();
    reload_config_with(&mut cfg, &mut editor, &mut modal, &mut services, || {});
    assert!(!quit_asks(&mut modal, &mut editor), "turned off");
}

/// Adding a site to a plugin with a configured service warns that running
/// services apply added sites only on restart (decision 0073), while removing
/// a site applies immediately without that warning.
#[test]
fn adding_sites_to_plugin_with_service_warns_about_service_restart() {
    let rev = "0123456789012345678901234567890123456789";
    let with_sites = |extra: &str, sites: &str| {
        format!(
            "config_version = 6\n{extra}[plugin.demo]\nurl = \"https://example.com/demo\"\n\
             rev = \"{rev}\"\n{sites}[plugin.demo.service]\nallow = [\"project-read\"]\n"
        )
    };
    let (_tmp, mut cfg, mut editor, mut modal, mut services) =
        reload_harness(&with_sites("", "sites = [\"a.example.com\"]\n"));
    let config_file = services.xdg_paths.as_ref().unwrap().config_file();

    // Adding a site warns that running services need a restart.
    std::fs::write(
        &config_file,
        with_sites("", "sites = [\"a.example.com\", \"b.example.com\"]\n"),
    )
    .unwrap();
    assert!(reload_config_with(
        &mut cfg,
        &mut editor,
        &mut modal,
        &mut services,
        || {}
    ));
    assert_eq!(
        modal.status_message(),
        Some("config.toml reloaded (running services apply added sites on restart)")
    );

    // Removing a site applies immediately with no restart warning.
    std::fs::write(
        &config_file,
        with_sites("", "sites = [\"a.example.com\"]\n"),
    )
    .unwrap();
    assert!(reload_config_with(
        &mut cfg,
        &mut editor,
        &mut modal,
        &mut services,
        || {}
    ));
    assert_eq!(modal.status_message(), Some("config.toml reloaded"));

    // Adding a site alongside a pinned option combines both notes.
    std::fs::write(
        &config_file,
        with_sites(
            "lsp = false\n",
            "sites = [\"a.example.com\", \"c.example.com\"]\n",
        ),
    )
    .unwrap();
    assert!(reload_config_with(
        &mut cfg,
        &mut editor,
        &mut modal,
        &mut services,
        || {}
    ));
    assert_eq!(
        modal.status_message(),
        Some(
            "config.toml reloaded (restart to apply: lsp; running services apply added sites on restart)"
        )
    );
}
