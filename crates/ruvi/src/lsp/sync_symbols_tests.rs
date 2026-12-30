//! The symbols of a file from a fake server that talks real LSP over stdio.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ruvi_core::coords::CharIdx;
use ruvi_protocols::lsp::navigate::NavKind;
use ruvi_protocols::lsp::sync::SyncHandle;
use ruvi_protocols::lsp::{ServerCommand, symbols::Symbol};

use super::*;

/// Gives a tree only to an editor that says it can read one, and one function
/// per line that starts with `fn `.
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
text, tree = "", False
at = lambda row, col: {"line": row, "character": col}
while True:
    m = read()
    if m is None or m.get("method") == "exit":
        break
    method, p = m.get("method"), m.get("params")
    if method == "initialize":
        doc = p["capabilities"]["textDocument"].get("documentSymbol", {})
        tree = doc.get("hierarchicalDocumentSymbolSupport", False)
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"capabilities": {
            "positionEncoding": "utf-8", "textDocumentSync": {"openClose": True, "change": 1},
            "documentSymbolProvider": True}}})
    elif method == "textDocument/didOpen":
        text = p["textDocument"]["text"]
    elif method == "textDocument/documentSymbol":
        found = []
        for row, line in enumerate(text.splitlines()):
            if tree and line.startswith("fn "):
                spot = {"start": at(row, 3), "end": at(row, 4)}
                found.append({"name": line[3:4], "kind": 12, "range": spot, "selectionRange": spot})
        send({"jsonrpc": "2.0", "id": m["id"], "result": found})
    elif method == "shutdown":
        send({"jsonrpc": "2.0", "id": m["id"], "result": None})
"#;

/// An editor on `text` and the servers for it. `None` without Python.
fn rig(text: &str) -> Option<(tempfile::TempDir, EditorState, LspSync)> {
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
    editor.open_text(text, Some(dir.path().join("a.rs")));
    let sync = LspSync::for_tests(SyncHandle::spawn(setup).unwrap());
    Some((dir, editor, sync))
}

/// Waits for the answer: the symbols, or `None` when there is a message or
/// the answer was dropped.
fn answer(editor: &mut EditorState, sync: &mut LspSync) -> Option<Vec<Symbol>> {
    let deadline = Instant::now() + Duration::from_secs(10);
    while sync.pending_nav.is_some() {
        assert!(Instant::now() < deadline, "no answer in 10 s");
        sync.sync(editor, false);
        std::thread::sleep(Duration::from_millis(5));
    }
    sync.take_symbols()
}

#[test]
fn a_server_gives_the_symbols_once() {
    let Some((_dir, mut editor, mut sync)) = rig("fn a() {}\n\nfn b() {}\n") else {
        return;
    };
    assert_eq!(sync.request(&mut editor, NavKind::Symbols), None);
    let found = answer(&mut editor, &mut sync).expect("symbols");
    let shown: Vec<_> = found.iter().map(|s| (s.name.as_str(), s.row)).collect();
    assert_eq!(shown, [("a", 0), ("b", 2)]);
    assert!(sync.take_symbols().is_none());
}

#[test]
fn a_file_without_symbols_says_so() {
    let Some((_dir, mut editor, mut sync)) = rig("// nothing\n") else {
        return;
    };
    sync.request(&mut editor, NavKind::Symbols);
    assert!(answer(&mut editor, &mut sync).is_none());
    assert_eq!(sync.take_message().as_deref(), Some("No symbols found"));
}

/// Why: a list that opens after the user moved on would take their keys.
#[test]
fn an_answer_after_the_cursor_moved_is_dropped() {
    let Some((_dir, mut editor, mut sync)) = rig("fn a() {}\n") else {
        return;
    };
    sync.request(&mut editor, NavKind::Symbols);
    editor.set_cursor(CharIdx(1));
    assert!(answer(&mut editor, &mut sync).is_none());
}
