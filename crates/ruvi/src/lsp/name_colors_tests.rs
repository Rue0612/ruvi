//! Colors of names asked from a stand-in server.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ruvi_core::coords::BufferRow;
use ruvi_core::editor::{MemoryClipboard, WindowOptions};
use ruvi_core::highlight::{HighlightGroup, RowHighlights};
use ruvi_protocols::lsp::ServerCommand;
use ruvi_protocols::lsp::manager::ServerDefinition;
use ruvi_protocols::lsp::sync::{Setup, SyncHandle};

use super::*;

/// Says that the first letter of every line is a module. It answers about
/// ranges when its first argument is `range`, else about whole files.
const SERVER: &str = r#"
import json, sys
by_range = sys.argv[1] == "range"
text = ""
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
def names(first, last):
    data = []
    for line in range(first, last):
        data += [first if line == first else 1, 0, 1, 0, 0]
    return {"data": data}
while True:
    m = read()
    if m is None or m.get("method") == "exit":
        break
    method = m.get("method")
    if method == "initialize":
        provider = {"legend": {"tokenTypes": ["namespace"], "tokenModifiers": []}}
        provider["range" if by_range else "full"] = True
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"capabilities": {
            "positionEncoding": "utf-8",
            "textDocumentSync": {"openClose": True, "change": 1},
            "semanticTokensProvider": provider}}})
    elif method == "textDocument/didOpen":
        text = m["params"]["textDocument"]["text"]
    elif method == "textDocument/semanticTokens/range" and by_range:
        r = m["params"]["range"]
        send({"jsonrpc": "2.0", "id": m["id"], "result": names(r["start"]["line"], r["end"]["line"] + 1)})
    elif method == "textDocument/semanticTokens/full" and not by_range:
        send({"jsonrpc": "2.0", "id": m["id"], "result": names(0, len(text.splitlines()))})
    elif "id" in m:
        send({"jsonrpc": "2.0", "id": m["id"], "result": None})
"#;

fn python() -> Option<PathBuf> {
    ["/usr/bin/python3", "/usr/local/bin/python3", "/bin/python3"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.exists())
}

/// An editor on a file of 300 lines, with a server that answers `kind`.
fn start(dir: &Path, python: PathBuf, kind: &str) -> (LspSync, EditorState) {
    let script = dir.join("server.py");
    std::fs::write(&script, SERVER).unwrap();
    let args = vec!["-I".into(), script.display().to_string(), kind.into()];
    let setup: Setup = Box::new(move || {
        let server = ServerDefinition {
            name: "names".into(),
            command: ServerCommand {
                program: python,
                args,
            },
            languages: vec!["rust".into()],
            root_markers: vec![],
            initialization_options: None,
            settings: None,
        };
        (vec![server], Arc::new(|_: &Path| true))
    });
    let sync = LspSync::for_tests(SyncHandle::spawn(setup).unwrap());

    let clipboard = Box::new(MemoryClipboard::new());
    let mut ed = EditorState::with_options(WindowOptions::default(), clipboard);
    let text = "a b\n".repeat(300);
    let file = dir.join("main.rs");
    std::fs::write(&file, &text).unwrap();
    ed.open_text(&text, Some(file));
    ed.set_viewport(80, 20);
    (sync, ed)
}

fn colors(ed: &EditorState, row: usize) -> Option<RowHighlights> {
    let snapshot = ed.render_snapshot("NORMAL", None, None);
    let rows = &snapshot.windows[0].syntax_highlights;
    rows.get(&BufferRow(row)).cloned()
}

fn tick(sync: &mut LspSync, ed: &mut EditorState, wanted: bool) {
    sync.sync(ed, false);
    sync.colors_tick(ed, wanted, false, Instant::now());
}

fn wait_for_colors(sync: &mut LspSync, ed: &mut EditorState) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while colors(ed, 0).is_none() {
        assert!(Instant::now() < deadline, "no colors in 10 s");
        std::thread::sleep(Duration::from_millis(10));
        tick(sync, ed, true);
    }
}

#[test]
fn names_take_the_servers_colors_also_in_a_closed_fold() {
    let Some(python) = python() else { return };
    for kind in ["range", "full"] {
        let dir = tempfile::tempdir().unwrap();
        let (mut sync, mut ed) = start(dir.path(), python.clone(), kind);
        wait_for_colors(&mut sync, &mut ed);
        let name = Some(vec![(0, 1, HighlightGroup::Module)]);
        assert_eq!(colors(&ed, 3), name, "{kind}, open");
        let spans = ed.active_buffer().server_colors().spans().len();
        assert!(spans < 200, "{kind}: only the lines near the screen");

        ed.close_fold_range(3, 200);
        assert_eq!(colors(&ed, 3), name, "{kind}, closed");
        sync.shutdown();
    }
}

#[test]
fn turning_the_option_off_takes_the_colors_away() {
    let Some(python) = python() else { return };
    let dir = tempfile::tempdir().unwrap();
    let (mut sync, mut ed) = start(dir.path(), python, "range");
    wait_for_colors(&mut sync, &mut ed);

    assert!(sync.colors_tick(&mut ed, false, false, Instant::now()));
    assert_eq!(colors(&ed, 0), None);
    wait_for_colors(&mut sync, &mut ed);
    sync.shutdown();
}
