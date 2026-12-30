//! The symbols of a file from a fake server that talks real LSP over stdio.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ruvi_core::coords::CharIdx;
use ruvi_protocols::lsp::navigate::NavKind;
use ruvi_protocols::lsp::sync::SyncHandle;
use ruvi_protocols::lsp::{ServerCommand, symbols::Symbol};

use super::*;
use crate::lsp::sync_actions::NO_SERVER;

/// Gives a tree only to an editor that says it can read one, and one function
/// per line that starts with `fn `. It gives up the first search of the
/// project, as rust-analyzer does when it learns more meanwhile.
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
text, tree, busy = "", False, True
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
            "documentSymbolProvider": True, "workspaceSymbolProvider": True}}})
    elif method == "textDocument/didOpen":
        text, uri = p["textDocument"]["text"], p["textDocument"]["uri"]
    elif method == "textDocument/documentSymbol":
        found = []
        for row, line in enumerate(text.splitlines()):
            if tree and line.startswith("fn "):
                spot = {"start": at(row, 3), "end": at(row, 4)}
                found.append({"name": line[3:4], "kind": 12, "range": spot, "selectionRange": spot})
        send({"jsonrpc": "2.0", "id": m["id"], "result": found})
    elif method == "workspace/symbol" and busy:
        busy = False
        send({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32801, "message": "content modified"}})
    elif method == "workspace/symbol":
        spot = {"uri": uri, "range": {"start": at(0, 3), "end": at(0, 4)}}
        send({"jsonrpc": "2.0", "id": m["id"], "result": [{"name": p["query"], "kind": 12, "location": spot}]})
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

#[test]
fn a_search_of_the_project_is_asked_again_when_the_server_gave_up() {
    let Some((dir, mut editor, mut sync)) = rig("fn a() {}\n") else {
        return;
    };
    assert_eq!(sync.cannot_find_symbols(&editor), None);
    sync.find_symbols(&editor, "a".to_owned());
    let deadline = Instant::now() + Duration::from_secs(10);
    let reply = loop {
        sync.sync(&mut editor, false);
        if let Some(reply) = sync.take_found_symbols() {
            break reply;
        }
        assert!(Instant::now() < deadline, "no answer in 10 s");
        std::thread::sleep(Duration::from_millis(5));
    };
    let found = reply.found.unwrap();
    assert_eq!(found[0].symbol.name, "a");
    assert_eq!(found[0].path, dir.path().join("a.rs"));
}

#[test]
fn a_file_without_a_language_cannot_search_the_project() {
    let Some((_dir, mut editor, mut sync)) = rig("fn a() {}\n") else {
        return;
    };
    editor.open_text("notes", None);
    assert_eq!(sync.cannot_find_symbols(&editor), Some(NO_SERVER));
}
