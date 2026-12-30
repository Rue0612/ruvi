//! Accepting an entry whose import the server only gives when asked for it,
//! against a fake server that talks real LSP over stdio.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ruvi_modal::{KeyCode, KeyModifiers, KeyPress, ModalEngine, ScopeContext};
use ruvi_protocols::lsp::ServerCommand;
use ruvi_protocols::lsp::manager::ServerDefinition;
use ruvi_protocols::lsp::sync::{Setup, SyncHandle};

use super::*;
use crate::config::CompletionConfig;

/// Works as rust-analyzer does: an entry that needs an import has `data`, and
/// the server gives the import only for the text the list was made for. It says
/// that it answers for single entries only to editors that also let it leave the
/// documentation out of the list.
/// `HashSlow` never gets an answer, and `HashBusy` an error.
const FAKE_SERVER: &str = r#"
import json, sys
def read():
    n = 0
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            return None
        if line in (b"\r\n", b"\n"):
            break
        if line.lower().startswith(b"content-length:"):
            n = int(line.split(b":")[1])
    return json.loads(sys.stdin.buffer.read(n))
def send(m):
    b = json.dumps(m).encode()
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(b) + b)
    sys.stdout.buffer.flush()
version = 0
def item(label, path, order):
    found = {"label": label, "sortText": order, "kind": 22}
    if path:
        found["labelDetails"] = {"detail": "(use %s)" % path}
        found["data"] = {"version": version, "path": path}
    return found
while True:
    m = read()
    if m is None or m.get("method") == "exit":
        break
    method, p = m.get("method"), m.get("params")
    if method == "initialize":
        lazy = p["capabilities"]["textDocument"]["completion"]["completionItem"].get("resolveSupport", {})
        lazy = lazy.get("properties", [])
        imports = "additionalTextEdits" in lazy
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"capabilities": {
            "positionEncoding": "utf-8", "textDocumentSync": {"openClose": True, "change": 1},
            "completionProvider": {"resolveProvider": "documentation" in lazy}}}})
    elif method in ("textDocument/didOpen", "textDocument/didChange"):
        version = p["textDocument"]["version"]
    elif method == "textDocument/completion":
        items = [item("Hash", None, "0")]
        if imports:
            items += [item("HashMap", "std::HashMap", "1"), item("HashMap", "other::HashMap", "2"),
                item("HashSlow", "std::HashSlow", "3"), item("HashBusy", "std::HashBusy", "4")]
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"isIncomplete": True, "items": items}})
    elif method == "completionItem/resolve" and p["label"] == "HashSlow":
        pass
    elif method == "completionItem/resolve" and p["label"] == "HashBusy":
        send({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32803, "message": "busy"}})
    elif method == "completionItem/resolve":
        if p["data"]["version"] == version:
            at = {"line": 0, "character": 0}
            p["additionalTextEdits"] = [{"range": {"start": at, "end": at},
                "newText": "use %s;\n" % p["data"]["path"]}]
        send({"jsonrpc": "2.0", "id": m["id"], "result": p})
    elif method == "shutdown":
        send({"jsonrpc": "2.0", "id": m["id"], "result": None})
"#;

struct Rig {
    _dir: tempfile::TempDir,
    editor: EditorState,
    modal: ModalEngine,
    sync: LspSync,
}

impl Rig {
    /// Insert mode in an empty file. `None` without Python.
    fn new() -> Option<Self> {
        let path = std::env::var_os("PATH")?;
        let python: PathBuf = std::env::split_paths(&path)
            .map(|dir| dir.join("python3"))
            .find(|candidate| candidate.is_file())?;
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("server.py");
        std::fs::write(&script, FAKE_SERVER).unwrap();
        let server = ServerDefinition {
            name: "fake".into(),
            command: ServerCommand {
                program: python,
                args: vec!["-I".into(), script.display().to_string()],
            },
            languages: vec!["rust".into()],
            root_markers: vec![],
            initialization_options: None,
            settings: None,
        };
        let setup: Setup = Box::new(|| (vec![server], Arc::new(|_: &Path| true)));
        let mut editor = EditorState::new();
        editor.open_text("", Some(dir.path().join("a.rs")));
        let mut rig = Self {
            _dir: dir,
            editor,
            modal: ModalEngine::new(),
            sync: LspSync::for_tests(SyncHandle::spawn(setup).unwrap()),
        };
        rig.press(KeyCode::Char('i'));
        Some(rig)
    }

    fn press(&mut self, code: KeyCode) {
        let key = KeyPress::new(code, KeyModifiers::NONE);
        if self
            .sync
            .menu_key(&mut self.editor, &mut self.modal, key)
            .is_some()
        {
            return;
        }
        let context = ScopeContext::new(self.editor.active_buffer_id());
        for action in self.modal.handle_key(key, &context) {
            self.modal.execute_action(action, &mut self.editor).unwrap();
        }
    }

    fn type_text(&mut self, text: &str) {
        for ch in text.chars() {
            self.press(KeyCode::Char(ch));
        }
    }

    fn tick(&mut self) {
        self.sync.sync(&mut self.editor, true);
        self.sync
            .accept_tick(&mut self.editor, &mut self.modal, Instant::now());
        self.sync
            .completion_tick(&mut self.editor, &CompletionConfig::default(), true);
    }

    fn text(&self) -> String {
        self.editor.active_buffer().rope().to_string()
    }

    fn wait(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done(self) {
            assert!(Instant::now() < deadline, "{what}: {:?}", self.text());
            self.tick();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Selects the entry with this `label` and `detail`.
    fn select(&mut self, label: &str, detail: &str) {
        let chosen = |rig: &Self| {
            let menu = rig.sync.completion.menu.as_ref();
            menu.and_then(CompletionMenu::selected).is_some_and(|e| {
                e.label == label && e.detail.as_deref().is_some_and(|d| d.contains(detail))
            })
        };
        self.wait("a menu", |rig| rig.sync.completion.menu.is_some());
        for _ in 0..5 {
            if chosen(self) {
                return;
            }
            self.press(KeyCode::Down);
        }
        panic!("no {label} {detail} in the menu");
    }
}

/// Why: the import and the name are one change to the user, so one undo has to
/// take back both.
#[test]
fn the_import_comes_with_the_name_in_one_change() {
    let Some(mut rig) = Rig::new() else { return };
    rig.type_text("Hash");
    rig.select("HashMap", "std");
    let before = rig.editor.active_buffer().version();
    rig.press(KeyCode::Tab);
    rig.wait("the import", |rig| {
        rig.text() == "use std::HashMap;\nHashMap"
    });
    assert_eq!(rig.editor.cursor(), CharIdx(rig.text().len()));
    let after = rig.editor.active_buffer().version();
    assert_eq!(after.0, before.0 + 1, "one change, not two");
    rig.type_text("::new");
    assert_eq!(rig.text(), "use std::HashMap;\nHashMap::new");

    rig.press(KeyCode::Esc);
    rig.press(KeyCode::Char('u'));
    assert_eq!(rig.text(), "use std::HashMap;\nHashMap");
    rig.press(KeyCode::Char('u'));
    assert_eq!(rig.text(), "Hash", "one undo takes back both");
}

/// Why: people type on while the list is on the screen, and a server like
/// rust-analyzer gives nothing for a list made for an older text.
#[test]
fn letters_typed_after_the_list_came_keep_the_import() {
    let Some(mut rig) = Rig::new() else { return };
    rig.type_text("Hash");
    rig.select("HashMap", "other");
    rig.type_text("M");
    rig.press(KeyCode::Tab);
    rig.wait("the import", |rig| {
        rig.text() == "use other::HashMap;\nHashMap"
    });
}

#[test]
fn an_entry_without_an_import_does_not_wait() {
    let Some(mut rig) = Rig::new() else { return };
    rig.type_text("Has");
    rig.wait("a menu", |rig| rig.sync.completion.menu.is_some());
    rig.press(KeyCode::Tab);
    assert_eq!(rig.text(), "Hash");
}

/// Why: a server that is slow or fails must not eat the name.
#[test]
fn without_an_answer_the_name_comes_alone_and_ruvi_says_so() {
    for label in ["HashSlow", "HashBusy"] {
        let Some(mut rig) = Rig::new() else { return };
        rig.type_text("Hash");
        rig.select(label, "std");
        rig.press(KeyCode::Tab);
        rig.wait("the name", |rig| rig.text() == label);
        let said = rig.sync.take_message().expect("a message");
        assert!(said.contains("import"), "{said}");
    }
}
