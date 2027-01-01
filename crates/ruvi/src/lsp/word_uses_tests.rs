//! The light on the uses of a word, against a fake server that talks real LSP
//! over stdio.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ruvi_core::coords::CharIdx;
use ruvi_modal::VisualKind;
use ruvi_protocols::lsp::ServerCommand;
use ruvi_protocols::lsp::manager::ServerDefinition;
use ruvi_protocols::lsp::sync::{Setup, SyncHandle};

use super::*;

const DELAY: Duration = Duration::from_millis(250);

/// Finds every `a` of a one-line file when asked about one. It gives up the
/// first time it is asked about a `b`, as rust-analyzer does when it learns
/// more about the project meanwhile.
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
text, gave_up = "", False
while True:
    m = read()
    if m is None or m.get("method") == "exit":
        break
    method, p = m.get("method"), m.get("params")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"capabilities": {
            "positionEncoding": "utf-8", "textDocumentSync": {"openClose": True, "change": 1},
            "documentHighlightProvider": True}}})
    elif method == "textDocument/didOpen":
        text = p["textDocument"]["text"]
    elif method == "textDocument/documentHighlight":
        under = text[p["position"]["character"]]
        if under == "b" and not gave_up:
            gave_up = True
            send({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32801, "message": "content modified"}})
            continue
        found = [{"range": {"start": {"line": 0, "character": i}, "end": {"line": 0, "character": i + 1}}}
                 for i, ch in enumerate(text) if ch == under and ch.isalpha()]
        send({"jsonrpc": "2.0", "id": m["id"], "result": found or None})
    elif method == "shutdown":
        send({"jsonrpc": "2.0", "id": m["id"], "result": None})
"#;

struct Rig {
    _dir: tempfile::TempDir,
    editor: EditorState,
    sync: LspSync,
    /// The time the ticks see: no test waits for the real one.
    now: Instant,
}

impl Rig {
    /// `a b a` with the cursor on the first letter. `None` without Python.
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
        editor.open_text("a b a\n", Some(dir.path().join("a.rs")));
        editor.sync_visible_viewports(40, 10, |_, _| 0);
        Some(Self {
            _dir: dir,
            editor,
            sync: LspSync::for_tests(SyncHandle::spawn(setup).unwrap()),
            now: Instant::now(),
        })
    }

    fn tick(&mut self, mode: Mode, delay: Option<Duration>) {
        self.sync.sync(&mut self.editor, false);
        self.sync.word_tick(&mut self.editor, mode, delay, self.now);
    }

    /// Rests for `updatetime` and waits for the answer.
    fn rest(&mut self, mode: Mode) {
        self.tick(mode, Some(DELAY));
        self.now += DELAY;
        self.tick(mode, Some(DELAY));
        self.settle();
    }

    fn settle(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.sync.word.pending.is_some() {
            assert!(Instant::now() < deadline, "no answer in 10 s");
            self.sync.sync(&mut self.editor, false);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The first bytes of what is lit.
    fn lit(&self) -> Vec<usize> {
        let snapshot = self.editor.render_snapshot("NORMAL", None, None);
        let rows = snapshot.windows[0].word_uses.values();
        rows.flatten().map(|&(start, _)| start).collect()
    }
}

#[test]
fn a_rest_lights_the_uses_and_a_move_puts_them_out() {
    let Some(mut rig) = Rig::new() else { return };
    rig.tick(Mode::Normal, Some(DELAY));
    assert_eq!(rig.sync.word_wait(rig.now), Some(DELAY));
    rig.now += DELAY / 2;
    rig.tick(Mode::Normal, Some(DELAY));
    assert!(rig.sync.word.pending.is_none(), "too early to ask");
    rig.now += DELAY;
    rig.tick(Mode::Normal, Some(DELAY));
    rig.settle();
    assert_eq!(rig.lit(), [0, 4]);
    // Nothing more to ask: the editor sleeps.
    rig.tick(Mode::Normal, Some(DELAY));
    assert_eq!(rig.sync.word_wait(rig.now), None);
    rig.editor.set_cursor(CharIdx(1));
    assert_eq!(rig.lit(), [0; 0]);
}

#[test]
fn insert_mode_lights_too_and_visual_mode_does_not_ask() {
    let Some(mut rig) = Rig::new() else { return };
    rig.rest(Mode::Visual(VisualKind::Char));
    assert_eq!(rig.lit(), [0; 0]);
    rig.rest(Mode::Insert);
    assert_eq!(rig.lit(), [0, 4]);
}

#[test]
fn a_server_that_gives_up_is_asked_again() {
    let Some(mut rig) = Rig::new() else { return };
    rig.editor.set_cursor(CharIdx(2));
    rig.rest(Mode::Normal);
    assert_eq!(rig.lit(), [0; 0]);
    rig.rest(Mode::Normal);
    assert_eq!(rig.lit(), [2]);
}

/// The cursor left before the answer came, and then came back.
#[test]
fn an_answer_that_came_too_late_is_asked_for_again() {
    let Some(mut rig) = Rig::new() else { return };
    rig.tick(Mode::Normal, Some(DELAY));
    rig.now += DELAY;
    rig.tick(Mode::Normal, Some(DELAY));
    rig.editor.set_cursor(CharIdx(1));
    rig.settle();
    rig.editor.set_cursor(CharIdx(0));
    assert_eq!(rig.lit(), [0; 0]);
    rig.rest(Mode::Normal);
    assert_eq!(rig.lit(), [0, 4]);
}

#[test]
fn turned_off_it_goes_out_and_asks_nothing() {
    let Some(mut rig) = Rig::new() else { return };
    rig.rest(Mode::Normal);
    assert_eq!(rig.lit(), [0, 4]);
    rig.tick(Mode::Normal, None);
    assert_eq!(rig.lit(), [0; 0]);
    assert_eq!(rig.sync.word_wait(rig.now), None);
}
