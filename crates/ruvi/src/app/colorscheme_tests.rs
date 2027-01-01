use std::fs;
use std::path::PathBuf;

use ruvi_modal::{Action, CommandId, KeyCode, KeyModifiers, KeyPress};
use tempfile::tempdir;

use super::*;
use crate::app::actions::{apply_host_requests, execute_single_action};
use crate::app::reload::reload_config_with;
use crate::app::theme_choice::{self, Themes};
use crate::config::PickerLayout;
use crate::features::picker::{self, Hooks, Picker};
use crate::theme::{DEFAULT_THEME, builtin_theme};

struct TestRig {
    _dir: tempfile::TempDir,
    editor: EditorState,
    modal: ModalEngine,
    config: RuviConfig,
    grid: CellGrid,
    services: RuntimeServices,
}

impl TestRig {
    fn new(config_toml: Option<&str>) -> Self {
        let dir = tempdir().unwrap();
        let config_dir = dir.path().join("config");
        let data_dir = dir.path().join("data");
        let state_dir = dir.path().join("state");
        fs::create_dir_all(&config_dir).unwrap();
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&state_dir).unwrap();
        let xdg = XdgPaths {
            config_dir,
            data_dir,
            state_dir,
        };
        if let Some(text) = config_toml {
            fs::write(xdg.config_file(), text).unwrap();
        }
        let (config, theme, _) = RuviConfig::load_with_theme(&xdg);
        let mut plugins = PluginHost::new();
        plugins.register(picker::plugin_spec(
            PathBuf::from("."),
            false,
            PickerLayout::default(),
            Hooks::default(),
        ));
        let mut services = RuntimeServices::bare(plugins);
        services.xdg_paths = Some(xdg);
        services.theme = Themes::new(theme);
        Self {
            _dir: dir,
            editor: EditorState::new(),
            modal: ModalEngine::new(),
            config,
            grid: CellGrid::new(80, 24),
            services,
        }
    }

    fn run_ex(&mut self, line: &str) {
        let cmd = ruvi_modal::parse_ex_command(line).unwrap();
        execute_single_action(
            Action::RunEx(cmd),
            &mut self.editor,
            &mut self.modal,
            &self.config,
            &mut self.grid,
            None,
            &mut self.services,
        )
        .unwrap();
    }

    fn open_theme_picker(&mut self) {
        execute_single_action(
            Action::Custom(CommandId::new("picker.themes")),
            &mut self.editor,
            &mut self.modal,
            &self.config,
            &mut self.grid,
            None,
            &mut self.services,
        )
        .unwrap();
        theme_choice::follow(&self.config, &mut self.services);
    }

    fn picker_key(&mut self, code: KeyCode, ctrl: bool) {
        let mods = KeyModifiers::new(false, ctrl, false);
        let kp = KeyPress::new(code, mods);
        let term = (self.grid.width(), self.grid.height());
        if let Some(requests) =
            self.services
                .plugins
                .handle_key(kp, &self.editor, self.modal.registry(), term)
        {
            apply_host_requests(
                requests,
                &mut self.editor,
                &mut self.modal,
                &self.config,
                &mut self.grid,
                &mut self.services,
            );
        }
        theme_choice::follow(&self.config, &mut self.services);
    }

    fn themes_dir(&self) -> PathBuf {
        self.services.xdg_paths.as_ref().unwrap().themes_dir()
    }

    fn config_file(&self) -> PathBuf {
        self.services.xdg_paths.as_ref().unwrap().config_file()
    }

    fn active_theme_name(&self) -> &str {
        self.services.theme.name(&self.config)
    }
}

#[test]
fn colorscheme_query_and_session_switch_emit_event_without_writing_config() {
    let mut rig = TestRig::new(None);
    assert_eq!(rig.active_theme_name(), DEFAULT_THEME);

    rig.run_ex("colorscheme");
    assert_eq!(rig.modal.status_message(), Some(DEFAULT_THEME));

    rig.run_ex("colo ruvi-light");
    assert_eq!(rig.active_theme_name(), "ruvi-light");
    assert_eq!(
        *rig.services.theme.current(),
        builtin_theme("ruvi-light", None).unwrap()
    );
    assert!(
        rig.services
            .plugin_events
            .contains(&PluginEvent::ColorScheme)
    );
    assert!(
        !rig.config_file().exists(),
        "plain :colorscheme must not create config.toml"
    );

    rig.run_ex("colorscheme");
    assert_eq!(rig.modal.status_message(), Some("ruvi-light"));
}

#[test]
fn colorscheme_save_persists_and_coordinates_with_config_reload() {
    let initial = "# Header comment\nconfig_version = 6\ntabstop = 4\n";
    let mut rig = TestRig::new(Some(initial));

    rig.run_ex("colorscheme --save ruvi-light");
    assert_eq!(rig.active_theme_name(), "ruvi-light");
    let saved = fs::read_to_string(rig.config_file()).unwrap();
    assert!(saved.contains("# Header comment"), "{saved}");
    assert!(saved.contains("theme = \"ruvi-light\""), "{saved}");
    assert!(saved.contains("tabstop = 4"), "{saved}");

    // Simulate WatchEvent::ConfigChanged firing right after --save.
    rig.services.plugin_events.clear();
    let mut invalidated = false;
    let changed = reload_config_with(
        &mut rig.config,
        &mut rig.editor,
        &mut rig.modal,
        &mut rig.services,
        || invalidated = true,
    );
    assert!(
        !changed,
        "self-saved theme must not trigger duplicate config reload"
    );
    assert!(!invalidated);
    assert_eq!(rig.config.theme, "ruvi-light");
    assert_eq!(rig.active_theme_name(), "ruvi-light");
    assert_eq!(rig.services.plugin_events, Vec::<PluginEvent>::new());
}

#[test]
fn colorscheme_malformed_custom_theme_reports_single_line_error_and_keeps_prior() {
    let mut rig = TestRig::new(None);
    fs::create_dir_all(rig.themes_dir()).unwrap();
    fs::write(rig.themes_dir().join("broken.toml"), "fg = [unclosed\n").unwrap();

    let before = rig.services.theme.current().clone();
    rig.run_ex("colorscheme --save broken");

    assert_eq!(*rig.services.theme.current(), before);
    assert_eq!(rig.active_theme_name(), DEFAULT_THEME);
    assert!(!rig.config_file().exists());
    let msg = rig.modal.status_message().expect("error message");
    assert!(msg.contains("broken"), "{msg}");
    assert!(!msg.contains('\n'), "must be single line: {msg}");
}

#[test]
fn picker_live_previews_and_restores_on_esc_and_ctrl_c() {
    let mut rig = TestRig::new(None);
    let original = rig.services.theme.current().clone();

    rig.open_theme_picker();
    assert!(rig.services.plugins.get::<Picker>().unwrap().is_open());
    assert_eq!(rig.services.plugins.get::<Picker>().unwrap().selected(), 0);

    // Move down to `ruvi-light`: live preview updates theme immediately, no event, no file write.
    rig.picker_key(KeyCode::Down, false);
    assert_eq!(
        *rig.services.theme.current(),
        builtin_theme("ruvi-light", None).unwrap()
    );
    assert_eq!(rig.services.plugin_events, Vec::<PluginEvent>::new());
    assert!(!rig.config_file().exists());

    // Esc closes picker and restores original theme cleanly.
    rig.picker_key(KeyCode::Esc, false);
    assert!(!rig.services.plugins.get::<Picker>().unwrap().is_open());
    assert_eq!(*rig.services.theme.current(), original);
    assert_eq!(rig.active_theme_name(), DEFAULT_THEME);

    // Repeat and cancel with Ctrl-c.
    rig.open_theme_picker();
    rig.picker_key(KeyCode::Char('n'), true);
    assert_eq!(
        *rig.services.theme.current(),
        builtin_theme("ruvi-light", None).unwrap()
    );
    rig.picker_key(KeyCode::Char('c'), true);
    assert!(!rig.services.plugins.get::<Picker>().unwrap().is_open());
    assert_eq!(*rig.services.theme.current(), original);
    assert!(!rig.config_file().exists());
}

#[test]
fn picker_enter_applies_and_ctrl_s_saves_theme() {
    let mut rig = TestRig::new(None);
    rig.open_theme_picker();
    // Move down to `ruvi-light` and press Enter (session only).
    rig.picker_key(KeyCode::Down, false);
    rig.picker_key(KeyCode::Enter, false);
    assert!(!rig.services.plugins.get::<Picker>().unwrap().is_open());
    assert_eq!(rig.active_theme_name(), "ruvi-light");
    assert!(
        rig.services
            .plugin_events
            .contains(&PluginEvent::ColorScheme)
    );
    assert!(!rig.config_file().exists());

    // Reopen: active theme `ruvi-light` (index 1) should be pre-selected.
    rig.open_theme_picker();
    assert_eq!(rig.services.plugins.get::<Picker>().unwrap().selected(), 1);
    // Move down to `catppuccin-mocha` and press Ctrl-s to save.
    rig.picker_key(KeyCode::Down, false);
    rig.picker_key(KeyCode::Char('s'), true);
    assert!(!rig.services.plugins.get::<Picker>().unwrap().is_open());
    assert_eq!(rig.active_theme_name(), "catppuccin-mocha");
    let saved = fs::read_to_string(rig.config_file()).unwrap();
    assert!(saved.contains("theme = \"catppuccin-mocha\""), "{saved}");
}
