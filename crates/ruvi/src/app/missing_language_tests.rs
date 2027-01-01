use std::sync::Arc;

use super::*;

struct Session {
    dir: tempfile::TempDir,
    editor: EditorState,
    modal: ModalEngine,
    config: RuviConfig,
    missing: MissingLanguage,
}

impl Session {
    fn new() -> Self {
        let mut editor = EditorState::new();
        editor.set_grammar_registry(Arc::new(GrammarRegistry::new(None)));
        Self {
            dir: tempfile::tempdir().unwrap(),
            editor,
            modal: ModalEngine::new(),
            config: RuviConfig::default(),
            missing: MissingLanguage::default(),
        }
    }

    fn open(&mut self, name: &str) {
        let path = self.dir.path().join(name);
        std::fs::write(&path, "text\n").unwrap();
        self.editor.open_file(&path).unwrap();
    }

    /// The message line after one more turn of the event loop.
    fn line(&mut self) -> Option<String> {
        let root = self.dir.path();
        let paths = XdgPaths::from_dirs(root.join("c"), root.join("d"), root.join("s"));
        (self.missing).tick(&self.editor, &mut self.modal, &self.config, Some(&paths));
        self.modal.status_message().map(str::to_owned)
    }
}

const MARKDOWN: &str = "No colors for markdown. Install: ruvi --install-grammar markdown";

#[test]
fn a_missing_language_is_told_once_with_its_command() {
    let mut session = Session::new();
    session.open("a.md");
    assert_eq!(session.line().as_deref(), Some(MARKDOWN));
    assert_eq!(session.line().as_deref(), Some(MARKDOWN), "it stays");
    session.open("b.md");
    assert_eq!(session.line(), None, "the same language, another file");
    session.open("c.lua");
    assert!(session.line().unwrap().contains("lua"));
}

#[test]
fn it_replaces_an_old_message_and_waits_for_a_new_one() {
    let mut session = Session::new();
    session.modal.set_status_message(Some("old".to_owned()));
    session.open("a.txt");
    assert_eq!(session.line().as_deref(), Some("old"));
    session.open("a.md");
    assert_eq!(session.line().as_deref(), Some(MARKDOWN));

    session.open("b.lua");
    session.modal.set_status_message(Some("new".to_owned()));
    for _ in 0..2 {
        assert_eq!(session.line().as_deref(), Some("new"));
    }
    session.modal.set_status_message(None);
    assert!(session.line().unwrap().contains("lua"));
}

#[test]
fn nothing_is_said_about_a_language_being_installed_turned_off_or_unknown() {
    let mut session = Session::new();
    let off = GrammarRegistry::new(None).with_disabled(["lua"]);
    session.editor.set_grammar_registry(Arc::new(off));
    session.config.treesitter.ensure_installed = vec!["rust".to_owned()];
    for file in ["a.rs", "a.lua", "a.txt"] {
        session.open(file);
        assert_eq!(session.line(), None, "{file}");
    }
}
