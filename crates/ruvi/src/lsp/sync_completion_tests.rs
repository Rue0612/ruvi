//! The completion menu against a fake server that talks real LSP over stdio.
//!
//! Verifies the whole path the user sees: typing a word asks the server, the
//! menu narrows to what is typed (also after more typing than the server saw),
//! `<C-n>` moves the selection and `<Tab>` replaces the typed word with the
//! entry even though the server's range ended earlier in the line.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ruvi_core::coords::CharIdx;
use ruvi_core::editor::EditorState;
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress};
use ruvi_protocols::lsp::ServerCommand;
use ruvi_protocols::lsp::manager::ServerDefinition;
use ruvi_protocols::lsp::sync::{Setup, SyncHandle};

use super::sync::LspSync;
use crate::config::CompletionConfig;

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
def item(label, order):
    return {"label": label, "sortText": order, "kind": 3, "textEdit": {
        "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 3}},
        "newText": label}}
while True:
    m = read()
    if m is None or m.get("method") == "exit":
        break
    if m.get("method") == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"capabilities": {
            "positionEncoding": "utf-8", "textDocumentSync": {"openClose": True, "change": 2},
            "completionProvider": {}}}})
    elif m.get("method") == "textDocument/completion":
        send({"jsonrpc": "2.0", "id": m["id"], "result": [
            item("print", "1"), item("println", "2"), item("format", "3")]})
    elif m.get("method") == "shutdown":
        send({"jsonrpc": "2.0", "id": m["id"], "result": None})
"#;

fn python() -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join("python3"))
        .find(|candidate| candidate.is_file())
}

fn key(code: KeyCode, ctrl: bool) -> KeyPress {
    KeyPress::new(
        code,
        KeyModifiers {
            ctrl,
            ..KeyModifiers::NONE
        },
    )
}

/// The menu as drawn: its lines and the selected one.
fn menu(editor: &EditorState) -> Option<(Vec<String>, usize)> {
    let float = editor.render_snapshot("INSERT", None, None).cursor_float?;
    let lines = float.lines.into_iter().map(|(_, l)| l).collect();
    Some((lines, float.selected?))
}

fn tick_until(sync: &mut LspSync, editor: &mut EditorState, done: impl Fn(&EditorState) -> bool) {
    let config = CompletionConfig::default();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done(editor) {
        sync.sync(editor, true);
        sync.completion_tick(editor, &config, true);
        assert!(Instant::now() < deadline, "the menu did not settle in 10 s");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn typing_opens_a_menu_that_narrows_and_tab_replaces_the_word() {
    let Some(python) = python() else { return };
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("server.py");
    std::fs::write(&script, FAKE_SERVER).unwrap();
    let setup: Setup = Box::new(move || {
        let definition = ServerDefinition {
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
        (vec![definition], Arc::new(|_: &Path| true))
    });
    let mut sync = LspSync::for_tests(SyncHandle::spawn(setup).unwrap());
    let mut editor = EditorState::new();
    editor.open_text("pri", Some(dir.path().join("a.rs")));
    editor.set_cursor(CharIdx(3));

    tick_until(&mut sync, &mut editor, |ed| menu(ed).is_some());
    let (lines, selected) = menu(&editor).unwrap();
    assert_eq!(lines.len(), 2, "`format` does not match `pri`: {lines:?}");
    assert!(lines[0].contains("print") && lines[1].contains("println"));
    assert_eq!(selected, 0);

    // Typing on: the server's range still ends at column 3.
    let (rope_len, buffer) = (3, editor.active_buffer_id());
    let buf = editor.buffer_mut(buffer).unwrap();
    let edit = ruvi_core::tx::Edit::new(
        ruvi_core::coords::ByteIdx(rope_len),
        ruvi_core::coords::ByteIdx(rope_len),
        "n",
    );
    let changes = ruvi_core::tx::ChangeSet::from_edits(vec![edit], buf.rope()).unwrap();
    buf.commit(ruvi_core::tx::Transaction::new(
        changes,
        None,
        None,
        None,
        ruvi_core::tx::TxOrigin::User,
    ))
    .unwrap();
    editor.set_cursor(CharIdx(4));
    sync.completion_tick(&mut editor, &CompletionConfig::default(), true);
    assert!(menu(&editor).is_some(), "still the same word");

    // Select `println` and accept it.
    for _ in 0..3 {
        let (lines, selected) = menu(&editor).unwrap();
        if lines[selected].contains("println") {
            break;
        }
        assert_eq!(
            sync.menu_key(&mut editor, key(KeyCode::Char('n'), true)),
            Some(true)
        );
    }
    assert_eq!(
        sync.menu_key(&mut editor, key(KeyCode::Tab, false)),
        Some(true)
    );
    assert_eq!(editor.active_buffer().rope().to_string(), "println");
    assert_eq!(editor.cursor(), CharIdx(7));
    assert!(menu(&editor).is_none(), "the menu closes after accepting");

    // The accepted text is not a question: no menu until the user types.
    sync.completion_tick(&mut editor, &CompletionConfig::default(), true);
    std::thread::sleep(Duration::from_millis(100));
    sync.sync(&mut editor, true);
    assert!(menu(&editor).is_none());
}

#[test]
fn leaving_insert_mode_or_turning_it_off_hides_the_menu() {
    // Why: a stale menu over Normal-mode text would swallow `<Tab>`.
    let Some(python) = python() else { return };
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("server.py");
    std::fs::write(&script, FAKE_SERVER).unwrap();
    let setup: Setup = Box::new(move || {
        let definition = ServerDefinition {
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
        (vec![definition], Arc::new(|_: &Path| true))
    });
    let mut sync = LspSync::for_tests(SyncHandle::spawn(setup).unwrap());
    let mut editor = EditorState::new();
    editor.open_text("pri", Some(dir.path().join("a.rs")));
    editor.set_cursor(CharIdx(3));
    tick_until(&mut sync, &mut editor, |ed| menu(ed).is_some());

    assert!(sync.completion_tick(&mut editor, &CompletionConfig::default(), false));
    assert!(menu(&editor).is_none());
    assert_eq!(
        sync.menu_key(&mut editor, key(KeyCode::Tab, false)),
        None,
        "Tab is the editor's again"
    );
}
