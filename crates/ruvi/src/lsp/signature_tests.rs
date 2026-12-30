//! The signature against a fake server that talks real LSP over stdio.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ruvi_core::editor::FloatStyle;

use ruvi_modal::{KeyCode, KeyModifiers, KeyPress, ScopeContext};
use ruvi_protocols::lsp::ServerCommand;
use ruvi_protocols::lsp::manager::ServerDefinition;
use ruvi_protocols::lsp::sync::{Setup, SyncHandle};

use super::*;

/// Knows one function, `f`, on a line of ASCII text: the current parameter is
/// how many commas are between its `(` and the cursor. It gives up after a
/// `9`, as rust-analyzer does when it learns more about the project meanwhile.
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
def help(before):
    call = before.rpartition("f(")
    if not call[1] or ")" in call[2]:
        return None
    return {"signatures": [{"label": "fn f(a: u8, b: u8)",
        "parameters": [{"label": "a: u8"}, {"label": "b: u8"}]}],
        "activeParameter": call[2].count(",")}
text = ""
while True:
    m = read()
    if m is None or m.get("method") == "exit":
        break
    method, p = m.get("method"), m.get("params")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"capabilities": {
            "positionEncoding": "utf-8", "textDocumentSync": {"openClose": True, "change": 1},
            "signatureHelpProvider": {"triggerCharacters": ["(", ","]}}}})
    elif method == "textDocument/didOpen":
        text = p["textDocument"]["text"]
    elif method == "textDocument/didChange":
        text = p["contentChanges"][-1]["text"]
    elif method == "textDocument/signatureHelp" and text[:p["position"]["character"]].endswith("9"):
        send({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32801, "message": "content modified"}})
    elif method == "textDocument/signatureHelp":
        send({"jsonrpc": "2.0", "id": m["id"], "result": help(text[:p["position"]["character"]])})
    elif method == "shutdown":
        send({"jsonrpc": "2.0", "id": m["id"], "result": None})
"#;

struct Rig {
    _dir: tempfile::TempDir,
    editor: EditorState,
    modal: ModalEngine,
    sync: LspSync,
    automatic: bool,
}

impl Rig {
    /// Insert mode at the end of `line`. `None` without Python.
    fn new(line: &str) -> Option<Self> {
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
        editor.open_text(line, Some(dir.path().join("a.rs")));
        let mut rig = Self {
            _dir: dir,
            editor,
            modal: ModalEngine::new(),
            sync: LspSync::for_tests(SyncHandle::spawn(setup).unwrap()),
            automatic: true,
        };
        rig.press(KeyCode::Char('A'));
        Some(rig)
    }

    fn press(&mut self, code: KeyCode) {
        let context = ScopeContext::new(self.editor.active_buffer_id());
        let key = KeyPress::new(code, KeyModifiers::NONE);
        for action in self.modal.handle_key(key, &context) {
            self.modal.execute_action(action, &mut self.editor).unwrap();
        }
    }

    fn type_text(&mut self, text: &str) {
        for ch in text.chars() {
            self.press(KeyCode::Char(ch));
            self.tick();
        }
    }

    fn tick(&mut self) {
        self.sync.sync(&mut self.editor, true);
        self.sync
            .signature_tick(&mut self.editor, &self.modal, self.automatic);
    }

    /// The parameter marked in the signature that shows.
    fn current(&self) -> Option<String> {
        let shown = self.editor.render_snapshot("INSERT", None, None).signature;
        let float = shown?;
        let mark = float.spans.iter().find(|s| s.style == FloatStyle::Current);
        Some(float.lines[0].1[mark?.bytes.clone()].to_owned())
    }

    fn wait_for(&mut self, current: Option<&str>) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.current().as_deref() != current {
            assert!(Instant::now() < deadline, "no {current:?} in 10 s");
            self.tick();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Ticks until every question has its answer.
    fn settle(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(10);
        self.tick();
        while self.sync.signature.pending.is_some() {
            assert!(Instant::now() < deadline, "no answer in 10 s");
            self.tick();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn toggle(&mut self) -> Option<String> {
        self.sync.request(&mut self.editor, NavKind::SignatureHelp)
    }
}

#[test]
fn typing_a_call_shows_its_signature_until_it_ends() {
    let Some(mut rig) = Rig::new("f") else { return };
    rig.type_text("(");
    rig.wait_for(Some("a: u8"));
    // The current parameter follows the text and the cursor.
    rig.type_text("1, ");
    rig.wait_for(Some("b: u8"));
    for _ in 0..2 {
        rig.press(KeyCode::Left);
    }
    rig.wait_for(Some("a: u8"));
    rig.press(KeyCode::End);
    rig.type_text("2)");
    rig.wait_for(None);
    assert!(rig.sync.take_message().is_none(), "nothing is said");
}

/// The text moves on while the server thinks.
#[test]
fn an_answer_to_an_older_text_is_followed_by_the_right_one() {
    let Some(mut rig) = Rig::new("f") else { return };
    rig.type_text("(1, 2");
    rig.wait_for(Some("b: u8"));
}

/// Regression: the signature closed, and stayed closed until the next `,`.
#[test]
fn a_server_that_gives_up_closes_nothing() {
    let Some(mut rig) = Rig::new("f") else { return };
    rig.type_text("(");
    rig.wait_for(Some("a: u8"));
    rig.type_text("9");
    rig.settle();
    assert_eq!(rig.current().as_deref(), Some("a: u8"));
    // Also when it was the first question.
    rig.press(KeyCode::Esc);
    rig.tick();
    rig.editor.set_signature(None);
    rig.press(KeyCode::Char('S'));
    rig.type_text("f(9");
    rig.settle();
    rig.type_text("1");
    rig.wait_for(Some("a: u8"));
}

#[test]
fn moving_into_a_call_opens_nothing() {
    let Some(mut rig) = Rig::new("f() ") else {
        return;
    };
    rig.settle();
    for _ in 0..2 {
        rig.press(KeyCode::Left);
        rig.settle();
    }
    assert_eq!(rig.current(), None);
}

#[test]
fn the_key_opens_and_closes_it_also_with_the_option_off() {
    let Some(mut rig) = Rig::new("f") else { return };
    rig.automatic = false;
    rig.type_text("(");
    rig.settle();
    assert_eq!(rig.current(), None, "only with the key");

    assert_eq!(rig.toggle(), None);
    rig.wait_for(Some("a: u8"));
    rig.type_text("1,");
    rig.wait_for(Some("b: u8"));
    assert_eq!(rig.toggle(), None);
    assert_eq!(rig.current(), None);
    rig.type_text(" 2");
    rig.settle();
    assert_eq!(rig.current(), None, "it stays closed");
}

#[test]
fn the_key_says_when_there_is_no_call() {
    let Some(mut rig) = Rig::new("x") else { return };
    assert_eq!(rig.toggle(), None, "asked");
    rig.settle();
    let said = rig.sync.take_message().unwrap();
    assert!(said.contains("signature help"), "{said}");
}

#[test]
fn leaving_insert_mode_forgets_the_call() {
    let Some(mut rig) = Rig::new("f") else { return };
    rig.type_text("(");
    rig.wait_for(Some("a: u8"));
    rig.press(KeyCode::Esc);
    rig.tick();
    assert!(!rig.sync.signature.follows);
}
