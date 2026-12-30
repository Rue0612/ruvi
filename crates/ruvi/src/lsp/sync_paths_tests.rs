//! File paths in the completion menu, with no language server.

use std::fs;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ruvi_core::editor::FloatStyle;
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress, ModalEngine};
use ruvi_protocols::lsp::sync::{Setup, SyncHandle};

use super::*;
use crate::config::CompletionConfig;

struct Rig {
    _dir: tempfile::TempDir,
    editor: EditorState,
    sync: LspSync,
    config: CompletionConfig,
}

impl Rig {
    /// `line` typed in a file beside `docs/`, `docs/a b.md`, `docs/old/` and
    /// `data.rs`.
    fn new(line: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("docs/old")).unwrap();
        fs::write(dir.path().join("docs/a b.md"), "").unwrap();
        fs::write(dir.path().join("data.rs"), "").unwrap();
        let setup: Setup = Box::new(|| (Vec::new(), Arc::new(|_: &Path| true)));
        let mut sync = LspSync::for_tests(SyncHandle::spawn(setup).unwrap());
        sync.folders.icons = true;
        let mut editor = EditorState::new();
        editor.open_text(line, Some(dir.path().join("notes.txt")));
        editor.set_cursor(CharIdx(line.chars().count()));
        Self {
            _dir: dir,
            editor,
            sync,
            config: CompletionConfig::default(),
        }
    }

    fn tick(&mut self) {
        self.sync
            .completion_tick(&mut self.editor, &self.config, true);
    }

    /// The lines of the menu once it opens.
    fn menu(&mut self) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.tick();
            if let Some(menu) = &self.sync.completion.menu {
                let lines = menu.snapshot(10).lines.into_iter();
                return lines.map(|(_, line)| line[3..].trim().to_owned()).collect();
            }
            assert!(Instant::now() < deadline, "no menu in 10 s");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn stays_closed(&mut self) {
        for _ in 0..20 {
            self.tick();
            assert!(self.sync.completion.menu.is_none());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn accept(&mut self) -> String {
        let tab = KeyPress::new(KeyCode::Tab, KeyModifiers::NONE);
        let taken = self
            .sync
            .menu_key(&mut self.editor, &mut ModalEngine::new(), tab);
        assert_eq!(taken, Some(true));
        self.editor.active_buffer().rope().to_string()
    }
}

#[test]
fn a_folder_is_followed_by_what_is_in_it() {
    let mut rig = Rig::new("see ./d");
    assert_eq!(rig.menu(), ["docs/", "data.rs"]);
    assert_eq!(rig.accept(), "see ./docs/");
    assert_eq!(rig.menu(), ["old/", "a b.md"]);
}

#[test]
fn the_whole_name_is_replaced() {
    // Why: `-`, `.` and blanks end a word but not a file name.
    let mut rig = Rig::new("open(\"docs/a b.");
    assert_eq!(rig.menu(), ["a b.md"]);
    assert_eq!(rig.accept(), "open(\"docs/a b.md");
    rig.stays_closed();
}

#[test]
fn nothing_opens_without_a_match_or_when_it_is_off() {
    Rig::new("./zzz").stays_closed();
    Rig::new("none/ \"none/").stays_closed();
    let mut rig = Rig::new("./");
    rig.config.paths = false;
    rig.stays_closed();
}

#[test]
fn files_have_their_icon() {
    let mut rig = Rig::new("./");
    rig.menu();
    let menu = rig.sync.completion.menu.as_ref().unwrap().snapshot(10);
    let styles: Vec<_> = menu.spans.iter().map(|span| span.style).collect();
    assert_eq!(
        styles,
        [FloatStyle::FolderIcon, FloatStyle::FileIcon("rust")]
    );
}
