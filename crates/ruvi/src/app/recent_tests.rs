use tempfile::tempdir;

use super::*;
use crate::config::history::HistoryConfig;

struct Rig {
    _dir: tempfile::TempDir,
    root: PathBuf,
    editor: EditorState,
    modal: ModalEngine,
    services: RuntimeServices,
}

impl Rig {
    fn new() -> Self {
        let dir = tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for name in ["a.txt", "b.txt", "c.txt"] {
            std::fs::write(root.join(name), "").unwrap();
        }
        Self {
            _dir: dir,
            root,
            editor: EditorState::new(),
            modal: ModalEngine::new(),
            services: RuntimeServices::bare(PluginHost::new()),
        }
    }

    fn open(&mut self, name: &str) {
        self.editor.open_file(&self.root.join(name)).unwrap();
        self.sync();
    }

    fn sync(&mut self) {
        let config = RuviConfig::default();
        sync_buffer_services(
            &mut self.editor,
            &mut self.modal,
            &mut self.services,
            &config,
        );
    }

    fn mru(&self) -> Vec<&str> {
        self.services
            .persistent_state
            .mru_files
            .iter()
            .filter_map(|p| p.file_name()?.to_str())
            .collect()
    }
}

#[test]
fn going_back_to_an_open_file_moves_it_to_the_front() {
    let mut rig = Rig::new();
    rig.open("a.txt");
    rig.open("b.txt");
    rig.open("c.txt");
    rig.open("a.txt");
    assert_eq!(rig.mru(), ["a.txt", "c.txt", "b.txt"]);
}

#[test]
fn the_file_in_use_stays_ahead_of_files_opened_with_it() {
    let mut rig = Rig::new();
    let first = rig.editor.open_file(&rig.root.join("a.txt")).unwrap();
    rig.editor.pin(first);
    rig.editor.open_file(&rig.root.join("b.txt")).unwrap();
    rig.editor.switch_buffer(first);
    rig.sync();
    assert_eq!(rig.mru(), ["a.txt", "b.txt"]);
}

#[test]
fn a_file_only_loaded_in_the_background_is_not_recent() {
    let mut rig = Rig::new();
    rig.open("a.txt");
    rig.editor
        .open_file_hidden(&rig.root.join("b.txt"))
        .unwrap();
    rig.sync();
    assert_eq!(rig.mru(), ["a.txt"]);
}

#[test]
fn quitting_keeps_the_order_of_use() {
    let mut rig = Rig::new();
    let state = rig.root.join("state.bin");
    let paths = PersistencePaths {
        state_file: state.clone(),
        ..PersistencePaths::from_data_dir(&rig.root)
    };
    let kept: HistoryConfig = toml::from_str("[files]\nenabled = true\n").unwrap();
    rig.services.history = History::start(&kept, None, Some(paths.clone()));
    rig.services.persistence = Some(paths);
    rig.open("a.txt");
    rig.open("b.txt");
    rig.open("a.txt");
    crate::app::buffers::persist_state_on_exit(
        &rig.editor,
        &rig.modal,
        &mut rig.services,
        &RuviConfig::default(),
    );
    let saved = PersistentState::load(&state).unwrap();
    assert_eq!(saved.mru_files[0], rig.root.join("a.txt"));
    assert_eq!(saved.mru_files[1], rig.root.join("b.txt"));
}

#[test]
fn the_list_leaves_out_the_current_file_and_missing_ones() {
    let rig = Rig::new();
    let mru: Vec<PathBuf> = ["a.txt", "gone.txt", "b.txt"]
        .iter()
        .map(|name| rig.root.join(name))
        .collect();
    let current = rig.root.join("a.txt");
    assert_eq!(recent_files(&mru, Some(&current)), [rig.root.join("b.txt")]);
}
