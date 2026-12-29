use std::fs;

use ruvi_core::overlays::DialogInput;
use ruvi_core::sandbox::Unsandboxed;

use super::*;
use crate::app::dialog::{DialogOwner, draw_for_test};
use crate::cli::ParsedCli;

fn blank_editor() -> EditorState {
    let mut editor = EditorState::new();
    editor.open_text("", None);
    editor
}

fn cli_no_files() -> ParsedCli {
    ParsedCli {
        files: Vec::new(),
        initial_line: None,
        pending_tree_dir: None,
        grammar_command: None,
        sync_packages: false,
        plugin_command: None,
        server_command: None,
        debugger_command: None,
    }
}

#[test]
fn should_prompt_only_on_first_start_without_files_on_unsandboxed_platforms() {
    let editor = blank_editor();
    let cli = cli_no_files();

    assert_eq!(should_prompt(true, None, &cli, &editor), None);
    assert_eq!(
        should_prompt(true, Some(Unsandboxed::Windows), &cli, &editor),
        Some(Unsandboxed::Windows)
    );
    assert_eq!(
        should_prompt(true, Some(Unsandboxed::Other), &cli, &editor),
        Some(Unsandboxed::Other)
    );
    // Second launch (config.toml already exists): never prompt again.
    assert_eq!(
        should_prompt(false, Some(Unsandboxed::Other), &cli, &editor),
        None
    );

    // Non-blank editor (e.g. stdin or edited buffer): do not prompt.
    let mut non_blank = blank_editor();
    non_blank.open_text("hello", None);
    assert_eq!(
        should_prompt(true, Some(Unsandboxed::Other), &cli, &non_blank),
        None
    );
}

#[test]
fn dialog_defaults_to_safe_choice_and_explains_caveat() {
    let win = dialog(Unsandboxed::Windows);
    assert_eq!(win.selected, KEEP_OFF_CHOICE);
    assert_eq!(win.cancel, KEEP_OFF_CHOICE);
    assert!(win.body.iter().any(|l| l.contains("WSL")));

    let other = dialog(Unsandboxed::Other);
    assert_eq!(other.selected, KEEP_OFF_CHOICE);
    assert_eq!(other.cancel, KEEP_OFF_CHOICE);
    for dialog in [win, other] {
        let body = dialog.body.join(" ");
        for told in ["downloads", "reading and deleting", "allow_unsandboxed"] {
            assert!(body.contains(told), "{told}: {body}");
        }
    }
}

#[test]
fn declining_or_cancelling_keeps_home_empty_and_skips_opt_in() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = XdgPaths::from_dirs(
        tmp.path().join("config"),
        tmp.path().join("data"),
        tmp.path().join("state"),
    );
    let mut services = RuntimeServices::bare(PluginHost::new());
    services.xdg_paths = Some(paths.clone());
    let mut editor = blank_editor();
    let mut modal = ModalEngine::new();
    let mut config = crate::config::shipped::shipped_config_for(Some(Unsandboxed::Other));

    assert!(services.dialog.open_unsandboxed_home(
        &mut editor,
        Unsandboxed::Other,
        dialog(Unsandboxed::Other)
    ));
    assert_eq!(
        services.dialog.owner(),
        Some(&DialogOwner::UnsandboxedHome(Unsandboxed::Other))
    );

    // Cancel via Esc.
    assert!(app::dialog::feed(
        DialogInput::Cancel,
        &mut editor,
        &mut modal,
        &mut config,
        &mut services,
        None,
    ));
    assert!(!services.dialog.is_open());
    assert_eq!(config.home, "");
    assert!(config.plugin.is_empty());
    assert!(!services.late_plugins.waits_for_home());
    assert!(!paths.config_file().exists());
}

#[test]
fn approving_persists_opt_in_and_awaits_home_screen() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = XdgPaths::from_dirs(
        tmp.path().join("config"),
        tmp.path().join("data"),
        tmp.path().join("state"),
    );
    // Simulate background write_on_first_start having written the platform config first.
    let cfg_path = paths.config_file();
    fs::create_dir_all(cfg_path.parent().unwrap()).unwrap();
    fs::write(
        &cfg_path,
        crate::config::shipped::shipped_config_text_for(Some(Unsandboxed::Other)),
    )
    .unwrap();

    let mut services = RuntimeServices::bare(PluginHost::new());
    services.xdg_paths = Some(paths.clone());
    let mut editor = blank_editor();
    let mut modal = ModalEngine::new();
    let mut config = crate::config::shipped::shipped_config_for(Some(Unsandboxed::Other));

    assert!(services.dialog.open_unsandboxed_home(
        &mut editor,
        Unsandboxed::Other,
        dialog(Unsandboxed::Other)
    ));
    draw_for_test(&mut editor);

    // Pick choice 0 ("Enable ruvi-home (unsandboxed)") with the approve key.
    assert!(app::dialog::feed(
        DialogInput::Shortcut('y'),
        &mut editor,
        &mut modal,
        &mut config,
        &mut services,
        None,
    ));
    assert!(!services.dialog.is_open());
    assert_eq!(config.home, "ruvi-home");
    let spec = config.plugin.get("ruvi-home").expect("ruvi-home declared");
    assert!(spec.allow_unsandboxed);
    assert!(services.late_plugins.waits_for_home());

    let disk_raw = fs::read_to_string(&cfg_path).unwrap();
    let disk_cfg: RuviConfig = toml::from_str(&disk_raw).unwrap();
    assert_eq!(disk_cfg.home, "ruvi-home");
    assert!(disk_cfg.plugin["ruvi-home"].allow_unsandboxed);
}

#[test]
fn dialog_is_dismissed_if_user_starts_working() {
    let mut services = RuntimeServices::bare(PluginHost::new());
    let mut editor = blank_editor();
    let modal = ModalEngine::new();

    assert!(services.dialog.open_unsandboxed_home(
        &mut editor,
        Unsandboxed::Other,
        dialog(Unsandboxed::Other)
    ));
    assert!(
        !services
            .dialog
            .dismiss_unsandboxed_home_if_working(&mut editor, &modal)
    );
    assert!(services.dialog.is_open());

    editor.open_text("user typed", None);
    assert!(
        services
            .dialog
            .dismiss_unsandboxed_home_if_working(&mut editor, &modal)
    );
    assert!(!services.dialog.is_open());
    assert!(editor.dialog().is_none());
}
