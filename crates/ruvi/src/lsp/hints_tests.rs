//! Unit and integration tests for viewport-scoped inlay hint scheduling,
//! scroll debouncing, multi-split merging, and coalesced progress refreshes.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ruvi_core::coords::VisualRow;
use ruvi_core::editor::{BufferId, EditorState, MemoryClipboard, WindowOptions};
use ruvi_core::layout::SplitAxis;
use ruvi_core::tx::BufferVersion;
use ruvi_protocols::lsp::ServerCommand;
use ruvi_protocols::lsp::manager::ServerDefinition;
use ruvi_protocols::lsp::progress::{ProgressEvent, ProgressKind};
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

fn progress_end(token: &str) -> ProgressEvent {
    ProgressEvent {
        server: "rust-analyzer".into(),
        token: token.into(),
        kind: ProgressKind::End { message: None },
    }
}

fn one_range(start: usize, end: usize) -> Vec<Range<usize>> {
    std::iter::once(start..end).collect()
}

#[test]
fn scroll_within_overscan_is_free_and_past_overscan_debounces() {
    let mut hints = HintRequests::default();
    let t0 = Instant::now();
    let id = BufferId(1);
    let v1 = BufferVersion(1);

    // Initial request covers 0..20 padded by OVERSCAN_LINES (50) -> 0..70.
    let initial = hints.plan_ranges(id, v1, 1000, one_range(0, 20), t0);
    assert_eq!(initial, one_range(0, 70));
    assert_eq!(hints.next_wait(false, t0), None);

    // Scrolling to 30..50 stays inside 0..70 -> no request and no timer.
    assert_eq!(
        hints.plan_ranges(
            id,
            v1,
            1000,
            one_range(30, 50),
            t0 + Duration::from_millis(10)
        ),
        Vec::<Range<usize>>::new()
    );
    assert_eq!(hints.next_wait(false, t0 + Duration::from_millis(10)), None);

    // Scrolling past 70 (to 80..100) starts the debounce timer without sending yet.
    let t_scroll = t0 + Duration::from_millis(20);
    assert_eq!(
        hints.plan_ranges(id, v1, 1000, one_range(80, 100), t_scroll),
        Vec::<Range<usize>>::new()
    );
    assert_eq!(hints.next_wait(false, t_scroll), Some(SCROLL_DEBOUNCE));
    assert_eq!(hints.next_wait(true, t_scroll), None);

    // Before debounce elapses, still nothing sent.
    assert_eq!(
        hints.plan_ranges(
            id,
            v1,
            1000,
            one_range(80, 100),
            t_scroll + Duration::from_millis(50)
        ),
        Vec::<Range<usize>>::new()
    );

    // After debounce elapses, sends padded range for the newly uncovered slice.
    let t_ready = t_scroll + SCROLL_DEBOUNCE;
    let after = hints.plan_ranges(id, v1, 1000, one_range(80, 100), t_ready);
    assert_eq!(after, one_range(30, 150));
    assert_eq!(hints.next_wait(false, t_ready), None);
}

#[test]
fn nearby_splits_union_and_disjoint_splits_request_separately() {
    let mut hints = HintRequests::default();
    let t0 = Instant::now();
    let v1 = BufferVersion(1);

    // Two nearby splits (0..20 -> 0..70 and 60..80 -> 10..130) union into 0..130.
    let nearby = hints.plan_ranges(BufferId(1), v1, 1000, vec![0..20, 60..80], t0);
    assert_eq!(nearby, one_range(0, 130));

    // Two distant splits (0..20 -> 0..70 and 500..520 -> 450..570) stay disjoint.
    let disjoint = hints.plan_ranges(BufferId(2), v1, 1000, vec![0..20, 500..520], t0);
    assert_eq!(disjoint, vec![0..70, 450..570]);
}

#[test]
fn progress_end_burst_coalesces_and_preserves_hidden_buffer_cache() {
    let mut hints = HintRequests::default();
    let t0 = Instant::now();
    let v1 = BufferVersion(1);
    let visible_id = BufferId(1);
    let hidden_id = BufferId(2);

    assert_eq!(
        hints.plan_ranges(visible_id, v1, 500, one_range(0, 20), t0),
        one_range(0, 70)
    );
    assert_eq!(
        hints.plan_ranges(hidden_id, v1, 500, one_range(0, 20), t0),
        one_range(0, 70)
    );

    let mut visible = BTreeMap::new();
    visible.insert(visible_id, one_range(0, 20));

    // First ProgressKind::End invalidates only the visible buffer.
    hints.on_progress(&progress_end("tok-1"));
    hints.apply_progress_cooldown(&visible, t0);
    assert!(!hints.asked.contains_key(&visible_id));
    assert!(hints.asked.contains_key(&hidden_id));

    // Re-populate visible buffer cache.
    assert_eq!(
        hints.plan_ranges(visible_id, v1, 500, one_range(0, 20), t0),
        one_range(0, 70)
    );

    // Burst of 5 ProgressKind::End events inside the cooldown window triggers 0 refreshes.
    for ms in [10u64, 20, 50, 100, 200] {
        let t = t0 + Duration::from_millis(ms);
        hints.on_progress(&progress_end(&format!("tok-{ms}")));
        hints.apply_progress_cooldown(&visible, t);
        assert!(
            hints.asked.contains_key(&visible_id),
            "must not invalidate during cooldown at +{ms}ms"
        );
    }
    assert!(
        hints
            .next_wait(false, t0 + Duration::from_millis(200))
            .is_some()
    );

    // Once cooldown expires, one coalesced refresh invalidates only visible_id.
    hints.apply_progress_cooldown(&visible, t0 + PROGRESS_COOLDOWN);
    assert!(!hints.asked.contains_key(&visible_id));
    assert!(hints.asked.contains_key(&hidden_id));
    assert_eq!(hints.next_wait(false, t0 + PROGRESS_COOLDOWN), None);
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
    assert!(sync.hints.asked.is_empty());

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
    sync.hints.scroll_debounce = Duration::from_millis(20);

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
