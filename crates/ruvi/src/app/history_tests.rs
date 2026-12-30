use tempfile::{TempDir, tempdir};

use super::*;

struct Rig {
    _dir: TempDir,
    config_file: PathBuf,
    paths: PersistencePaths,
}

impl Rig {
    /// A data folder as an older Ruvi left it: everything saved, no settings.
    fn old(config_text: &str) -> Self {
        let dir = tempdir().unwrap();
        let paths = PersistencePaths::from_data_dir(dir.path());
        let mut state = PersistentState::default();
        state.record_mru("/a".into());
        state.push_command_history("w".to_owned());
        state.push_search_history("needle".to_owned());
        state.set_last_cursor(Path::new("/a"), 1, 0);
        state.save(&paths.state_file).unwrap();
        std::fs::create_dir_all(&paths.undo_dir).unwrap();
        std::fs::write(paths.undo_dir.join("x.undo"), "old text").unwrap();
        let config_file = dir.path().join("config.toml");
        std::fs::write(&config_file, config_text).unwrap();
        Self {
            _dir: dir,
            config_file,
            paths,
        }
    }

    fn start(&self, config: &str) -> History {
        let config: HistoryConfig = toml::from_str(config).unwrap();
        History::start(&config, Some(&self.config_file), Some(self.paths.clone()))
    }

    fn undo_left(&self) -> bool {
        self.paths.undo_dir.join("x.undo").exists()
    }
}

#[test]
fn updating_erases_what_was_not_turned_on() {
    let rig = Rig::old("");
    let history = rig.start("");
    assert_eq!(history.loaded(), PersistentState::default());
    assert!(!rig.paths.state_file.exists());
    assert!(!rig.undo_left());
}

#[test]
fn what_was_turned_on_before_updating_is_kept() {
    let rig = Rig::old("");
    let history = rig.start("[commands]\nenabled = true\n[undo]\nenabled = true\n");
    let loaded = history.loaded();
    assert_eq!(loaded.command_history, ["w"]);
    assert_eq!(loaded.search_history.len(), 0);
    assert_eq!(loaded.last_cursors.len(), 0);
    assert!(rig.undo_left());
}

#[test]
fn quitting_writes_nothing_while_everything_is_off() {
    let rig = Rig::old("");
    let mut history = rig.start("");
    let mut state = PersistentState::default();
    state.record_mru("/b".into());
    state.push_command_history("q".to_owned());
    history.used("/b".into());
    history.save(&state);
    assert!(!rig.paths.state_file.exists());
    assert!(!rig.paths.ages_file.exists());
}

#[test]
fn a_broken_config_leaves_the_disk_alone() {
    let rig = Rig::old("number = [oops\n");
    let mut history = rig.start("");
    history.save(&PersistentState::default());
    assert!(rig.paths.state_file.exists());
    assert!(rig.undo_left());
}

#[test]
fn turning_one_off_while_running_erases_and_forgets_it() {
    let rig = Rig::old("");
    let on = "[commands]\nenabled = true\n[search]\nenabled = true\n";
    let mut history = rig.start(on);
    let mut state = history.loaded();
    let only_search: HistoryConfig = toml::from_str("[search]\nenabled = true\n").unwrap();
    history.configure(&only_search, Some(&rig.config_file), &mut state);
    assert_eq!(state.command_history.len(), 0);
    let disk = PersistentState::load(&rig.paths.state_file).unwrap();
    assert_eq!(disk.command_history.len(), 0);
    assert_eq!(disk.search_history, ["needle"]);
}

#[test]
fn breakpoints_come_back_only_while_they_are_kept() {
    const ON: &str = "[breakpoints]\nenabled = true\n";
    let rig = Rig::old("");
    let project = tempdir().unwrap();
    let file = project.path().join("a.rs");
    std::fs::write(&file, "a\n").unwrap();
    // How many come back with `config`; it then quits with one.
    let back = |config| {
        let mut history = rig.start(config);
        let mut editor = EditorState::new();
        editor.open_file(&file).unwrap();
        history.restore_breakpoints(project.path(), &mut editor);
        let back = editor.breakpoints().len();
        if back == 0 {
            editor.toggle_breakpoint();
        }
        history.save_breakpoints(&editor);
        back
    };
    assert_eq!(back(""), 0);
    assert_eq!(back(ON), 0, "off wrote nothing");
    assert_eq!(back(ON), 1);
    assert_eq!(back(""), 0);
    assert_eq!(back(ON), 0, "off erased it");
}
