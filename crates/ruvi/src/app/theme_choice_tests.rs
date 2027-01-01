use ruvi_modal::{KeyCode, KeyModifiers, KeyPress};
use ruvi_tui::ui::Color;

use super::*;
use crate::config::PickerLayout;
use crate::features::picker::{Hooks, plugin_spec};
use crate::theme::builtin_theme;

/// A theme whose text is this color.
const OWN_THEME: &str = "transparent_background = false\nfg = \"#010203\"\n";
const OWN_FG: Color = Color::Rgb(1, 2, 3);

/// The user's `config.toml`.
const CONFIG: &str = "config_version = 6\n# mine\nnumber = true\n";

struct Rig {
    editor: EditorState,
    modal: ModalEngine,
    config: RuviConfig,
    grid: CellGrid,
    services: RuntimeServices,
    _dir: tempfile::TempDir,
}

impl Rig {
    /// Ruvi with `ruvi-dark` in use, and `mine` and the broken `zz` in the
    /// themes folder. The list is open.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let paths = XdgPaths::from_dirs(
            dir.path().join("config"),
            dir.path().join("data"),
            dir.path().join("state"),
        );
        std::fs::create_dir_all(paths.themes_dir()).unwrap();
        std::fs::write(paths.themes_dir().join("mine.toml"), OWN_THEME).unwrap();
        std::fs::write(paths.themes_dir().join("zz.toml"), "fg = [unclosed\n").unwrap();
        std::fs::write(paths.config_file(), CONFIG).unwrap();
        let mut host = PluginHost::new();
        let layout = PickerLayout::default();
        let spec = plugin_spec(dir.path().into(), false, layout, Hooks::default());
        host.register(spec);
        let mut services = RuntimeServices::bare(host);
        services.xdg_paths = Some(paths);
        let config = RuviConfig::default();
        services.theme.reload(&config, services.xdg_paths.as_ref());
        let mut rig = Self {
            editor: EditorState::new(),
            modal: ModalEngine::new(),
            config,
            grid: CellGrid::new(100, 30),
            services,
            _dir: dir,
        };
        rig.open();
        rig
    }

    fn open(&mut self) {
        crate::app::search_lists::open(
            "picker.themes",
            &mut self.editor,
            &mut self.modal,
            &self.config,
            &mut self.grid,
            &mut self.services,
        );
        follow(&self.config, &mut self.services);
    }

    fn press(&mut self, code: KeyCode) {
        let requests = self.services.plugins.handle_key(
            KeyPress::new(code, KeyModifiers::NONE),
            &self.editor,
            self.modal.registry(),
            (self.grid.width(), self.grid.height()),
        );
        crate::app::actions::apply_host_requests(
            requests.expect("the list has focus"),
            &mut self.editor,
            &mut self.modal,
            &self.config,
            &mut self.grid,
            &mut self.services,
        );
        follow(&self.config, &mut self.services);
    }

    /// Searches for `name`, which selects it.
    fn find(&mut self, name: &str) {
        for ch in name.chars() {
            self.press(KeyCode::Char(ch));
        }
    }

    /// Reads `config.toml` again, as when it is saved.
    fn reload(&mut self) -> bool {
        crate::app::reload::reload_config_with(
            &mut self.config,
            &mut self.editor,
            &mut self.modal,
            &mut self.services,
            || {},
        )
    }

    /// The text of `config.toml`.
    fn saved(&self) -> String {
        let paths = self.services.xdg_paths.as_ref().unwrap();
        std::fs::read_to_string(paths.config_file()).unwrap()
    }

    fn shown(&self) -> &UiTheme {
        self.services.theme.current()
    }
}

fn built_in(name: &str) -> UiTheme {
    builtin_theme(name, None).unwrap()
}

/// Why: leaving the list must cost nothing, whatever was looked at.
#[test]
fn moving_shows_each_theme_and_leaving_gives_the_old_one_back() {
    let mut rig = Rig::new();
    assert_eq!(rig.shown().fg, built_in("ruvi-dark").fg);
    rig.press(KeyCode::Down);
    assert_eq!(rig.shown().bg, built_in("ruvi-light").bg);
    rig.find("mine");
    assert_eq!(rig.shown().fg, OWN_FG);
    rig.press(KeyCode::Esc);
    assert_eq!(rig.shown().bg, built_in("ruvi-dark").bg);
    assert_eq!(rig.services.plugin_events, [] as [PluginEvent; 0]);
}

#[test]
fn a_chosen_theme_stays_and_the_list_opens_on_it() {
    let mut rig = Rig::new();
    rig.find("mine");
    rig.press(KeyCode::Enter);
    assert_eq!(rig.shown().fg, OWN_FG);
    let message = rig.modal.status_message();
    assert_eq!(message, Some("Theme mine, saved in config.toml"));
    let saved = format!("{CONFIG}theme = \"mine\"\n");
    assert_eq!(rig.saved(), saved);
    rig.open();
    let picker = rig.services.plugins.get::<Picker>().unwrap();
    assert_eq!(picker.selected_theme(), Some("mine"));
    rig.press(KeyCode::Up);
    rig.press(KeyCode::Esc);
    assert_eq!(rig.shown().fg, OWN_FG);
}

/// Why: a saved theme file reloads what is on the screen, not what
/// `config.toml` names.
#[test]
fn a_saved_theme_file_keeps_the_choice() {
    let mut rig = Rig::new();
    rig.find("mine");
    rig.press(KeyCode::Enter);
    let paths = rig.services.xdg_paths.clone().unwrap();
    let file = paths.themes_dir().join("mine.toml");
    std::fs::write(file, OWN_THEME.replace("#010203", "#040506")).unwrap();
    rig.services.theme.reload(&rig.config, Some(&paths));
    assert_eq!(rig.shown().fg, Color::Rgb(4, 5, 6));
    rig.services.theme.forget_choice();
    rig.services.theme.reload(&rig.config, Some(&paths));
    assert_eq!(rig.shown().fg, built_in("ruvi-dark").fg);
}

#[test]
fn a_theme_that_cannot_load_says_why_and_changes_nothing() {
    let mut rig = Rig::new();
    rig.find("zz");
    assert_eq!(rig.shown().bg, built_in("ruvi-dark").bg);
    let (theme, mut grid) = (rig.shown().clone(), CellGrid::new(100, 30));
    rig.services.plugins.render(&mut grid, &theme);
    let screen: String = (0..30).map(|row| grid.row_text(row) + "\n").collect();
    assert!(screen.contains(BROKEN), "{screen}");
    rig.press(KeyCode::Enter);
    assert!(rig.modal.message_is_error());
    let message = rig.modal.status_message().unwrap();
    assert!(message.contains("failed to parse theme"), "{message}");
    assert_eq!(rig.shown().bg, built_in("ruvi-dark").bg);
}

/// Why: looking at themes must not write the user's file.
#[test]
fn only_enter_writes_the_file() {
    let mut rig = Rig::new();
    rig.find("mine");
    rig.press(KeyCode::Esc);
    assert_eq!(rig.saved(), CONFIG);
}

#[test]
fn a_file_that_cannot_be_written_keeps_the_choice_and_says_why() {
    let mut rig = Rig::new();
    let paths = rig.services.xdg_paths.clone().unwrap();
    std::fs::write(paths.config_file(), "theme = [").unwrap();
    rig.find("mine");
    rig.press(KeyCode::Enter);
    assert_eq!(rig.shown().fg, OWN_FG);
    assert!(rig.modal.message_is_error());
    let message = rig.modal.status_message().unwrap();
    assert!(message.contains("until Ruvi closes"), "{message}");
    assert_eq!(rig.saved(), "theme = [");
}

/// Why: Ruvi reads its own write like any save, and must not draw and report
/// again what is already on the screen.
#[test]
fn reading_the_saved_choice_changes_nothing() {
    let mut rig = Rig::new();
    let paths = rig.services.xdg_paths.clone().unwrap();
    rig.config = RuviConfig::load_from_path(&paths.config_file()).0;
    rig.find("mine");
    rig.press(KeyCode::Enter);
    assert!(!rig.reload());
    assert_eq!(rig.config.theme, "mine");
    assert_eq!(rig.shown().fg, OWN_FG);
    let message = rig.modal.status_message();
    assert_eq!(message, Some("Theme mine, saved in config.toml"));
    std::fs::write(paths.config_file(), CONFIG).unwrap();
    assert!(rig.reload());
    assert_eq!(rig.shown().bg, built_in("ruvi-dark").bg);
}
