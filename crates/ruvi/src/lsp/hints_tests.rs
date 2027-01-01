//! Inlay hints asked from a stand-in server for the lines on the screen.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ruvi_core::coords::VisualRow;
use ruvi_core::editor::{MemoryClipboard, WindowOptions};
use ruvi_core::layout::SplitAxis;
use ruvi_protocols::lsp::ServerCommand;
use ruvi_protocols::lsp::manager::ServerDefinition;
use ruvi_protocols::lsp::sync::{Setup, SyncHandle};

use super::*;

const INLAY_SERVER: &str = r#"
import json, sys
log_path = sys.argv[1]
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
while True:
    m = read()
    if m is None or m.get("method") == "exit":
        break
    if m.get("method") == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"capabilities": {
            "positionEncoding": "utf-8",
            "textDocumentSync": {"openClose": True, "change": 2},
            "inlayHintProvider": True}}})
    elif m.get("method") == "textDocument/inlayHint":
        uri = m["params"]["textDocument"]["uri"]
        r = m["params"]["range"]
        s, e = r["start"]["line"], r["end"]["line"]
        with open(log_path, "a") as f:
            f.write("%s %d..%d\n" % (uri, s, e))
        send({"jsonrpc": "2.0", "id": m["id"], "result": [
            {"position": {"line": s, "character": 5}, "label": ": i32"}]})
    elif m.get("method") == "shutdown":
        send({"jsonrpc": "2.0", "id": m["id"], "result": None})
"#;

fn python() -> Option<PathBuf> {
    ["/usr/bin/python3", "/usr/local/bin/python3", "/bin/python3"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.exists())
}

fn editor() -> EditorState {
    EditorState::with_options(WindowOptions::default(), Box::new(MemoryClipboard::new()))
}

#[test]
fn twenty_buffers_with_two_visible_splits_queries_only_visible_viewports() {
    let Some(python) = python() else { return };
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("inlay_server.py");
    let log_file = dir.path().join("inlay.log");
    std::fs::write(&script, INLAY_SERVER).unwrap();

    let log_arg = log_file.display().to_string();
    let setup: Setup = Box::new(move || {
        (
            vec![ServerDefinition {
                name: "inlay".into(),
                command: ServerCommand {
                    program: python,
                    args: vec!["-I".into(), script.display().to_string(), log_arg],
                },
                languages: vec!["rust".into()],
                root_markers: vec![],
                initialization_options: None,
                settings: None,
            }],
            Arc::new(|_: &Path| true),
        )
    });
    let handle = SyncHandle::spawn(setup).unwrap();
    let mut sync = LspSync::for_tests(handle);

    let mut ed = editor();
    ed.set_inlay_hints_default(true);
    let content = "let x = 1;\n".repeat(1000);
    let mut ids = Vec::new();
    for i in 0..20 {
        let path = dir.path().join(format!("file_{i:02}.rs"));
        std::fs::write(&path, &content).unwrap();
        ids.push(ed.open_text(&content, Some(path)));
    }
    ed.set_viewport(80, 20);

    // Active tab has two splits: file_00 at top, file_01 scrolled to line 300.
    ed.switch_buffer(ids[0]);
    let _split = ed.split_active(SplitAxis::Vertical, true);
    ed.switch_buffer(ids[1]);
    ed.set_viewport(80, 20);
    ed.set_active_top_visual_row(VisualRow(300));

    // Inactive tab shows file_02.
    let active_tab = ed.active_tab_id();
    let _inactive = ed.new_tab();
    ed.switch_buffer(ids[2]);
    ed.switch_tab(active_tab);

    // Insert mode suppresses requests.
    sync.sync(&mut ed, true);
    assert!(sync.views.hints.asked.is_empty());

    // Normal mode requests only the 2 visible buffers in the active tabpage.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        sync.sync(&mut ed, false);
        let got0 = !ed.buffer(ids[0]).unwrap().inlays().spans().is_empty();
        let got1 = !ed.buffer(ids[1]).unwrap().inlays().spans().is_empty();
        if got0 && got1 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for inlay hints"
        );
        std::thread::sleep(Duration::from_millis(10));
    }

    // Give the server a brief moment to flush any unexpected requests.
    std::thread::sleep(Duration::from_millis(50));
    sync.sync(&mut ed, false);

    let log = std::fs::read_to_string(&log_file).unwrap();
    let entries: Vec<&str> = log.lines().collect();
    assert_eq!(
        entries.len(),
        2,
        "expected exactly 2 inlay hint requests for 2 visible splits, got:\n{log}"
    );
    assert!(entries.iter().any(|l| l.contains("file_00.rs")));
    assert!(entries.iter().any(|l| l.contains("file_01.rs")));
    for entry in &entries {
        let range_str = entry.split_whitespace().nth(1).unwrap();
        let (s, e) = range_str.split_once("..").unwrap();
        let span = e.parse::<usize>().unwrap() - s.parse::<usize>().unwrap();
        assert!(
            span < 200,
            "expected viewport + overscan range, got {entry}"
        );
    }

    // Hidden buffers and inactive tab buffer must have no inlay hints.
    for &hidden in &ids[2..] {
        assert!(ed.buffer(hidden).unwrap().inlays().spans().is_empty());
    }

    // Toggling inlay hints off on active buffer clears its hints.
    assert!(!ed.toggle_inlay_hints());
    assert!(sync.sync(&mut ed, false));
    assert!(ed.buffer(ids[1]).unwrap().inlays().spans().is_empty());

    sync.shutdown();
}

#[test]
fn scrolling_past_overscan_preserves_other_split_hints() {
    let Some(python) = python() else { return };
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("inlay_server.py");
    let log_file = dir.path().join("scroll.log");
    std::fs::write(&script, INLAY_SERVER).unwrap();

    let log_arg = log_file.display().to_string();
    let setup: Setup = Box::new(move || {
        (
            vec![ServerDefinition {
                name: "inlay".into(),
                command: ServerCommand {
                    program: python,
                    args: vec!["-I".into(), script.display().to_string(), log_arg],
                },
                languages: vec!["rust".into()],
                root_markers: vec![],
                initialization_options: None,
                settings: None,
            }],
            Arc::new(|_: &Path| true),
        )
    });
    let handle = SyncHandle::spawn(setup).unwrap();
    let mut sync = LspSync::for_tests(handle);
    sync.views.hints.scroll_debounce = Duration::from_millis(20);

    let mut ed = editor();
    ed.set_inlay_hints_default(true);
    let content = "let x = 1;\n".repeat(1000);
    let path = dir.path().join("shared.rs");
    std::fs::write(&path, &content).unwrap();
    let id = ed.open_text(&content, Some(path));
    ed.set_viewport(80, 20);
    let _second = ed.split_active(SplitAxis::Vertical, true);
    ed.set_viewport(80, 20);

    // Wait for initial hints around line 0.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        sync.sync(&mut ed, false);
        if !ed.buffer(id).unwrap().inlays().spans().is_empty() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for initial hints"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let first_hint_pos = ed.buffer(id).unwrap().inlays().spans()[0].pos;

    // Scroll the second split far past overscan to line 500.
    ed.set_active_top_visual_row(VisualRow(500));
    loop {
        sync.sync(&mut ed, false);
        if ed.buffer(id).unwrap().inlays().spans().len() >= 2 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for scrolled hints"
        );
        std::thread::sleep(Duration::from_millis(10));
    }

    let spans = ed.buffer(id).unwrap().inlays().spans();
    assert!(
        spans.iter().any(|s| s.pos == first_hint_pos),
        "first split's hint must be preserved after second split scrolls: {spans:?}"
    );
    assert!(
        spans.iter().any(|s| s.pos > first_hint_pos),
        "second split must receive its own scrolled hint: {spans:?}"
    );
    sync.shutdown();
}
