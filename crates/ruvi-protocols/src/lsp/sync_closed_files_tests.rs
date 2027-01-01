//! What servers say about files that are not open in the editor.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ropey::Rope;
use ruvi_core::diagnostics::DiagnosticSeverity;
use ruvi_core::tx::BufferVersion;

use super::tests::{python_def, which_python};
use super::{ClosedFileProblems, DiagnosticsUpdate, Setup, SyncCommand, SyncHandle, SyncNotice};

/// After a file is opened, says that `other.rs` has a warning and an error,
/// that a library outside the project has an error, and then that `other.rs`
/// is fine again.
const CHECKING_SERVER: &str = r#"
import json, os, sys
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
def publish(uri, severities):
    spot = {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}
    send({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": {"uri": uri,
        "diagnostics": [{"range": spot, "severity": s, "message": "m"} for s in severities]}})
while True:
    m = read()
    if m is None or m.get("method") == "exit":
        break
    if m.get("method") in ("initialize", "shutdown"):
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"capabilities": {
            "textDocumentSync": {"openClose": True, "change": 1, "save": True}}}})
    elif m.get("method") == "textDocument/didOpen":
        publish("file:///somewhere/else/lib.rs", [1])
        publish(m["params"]["textDocument"]["uri"].replace("a.rs", "other.rs"), [2, 1, 4])
    elif m.get("method") == "textDocument/didSave":
        publish(m["params"]["textDocument"]["uri"].replace("a.rs", "other.rs"), [])
"#;

/// The diagnostics of `notice`, which must be about an open file.
pub(in crate::lsp) fn open_file_update(notice: Option<SyncNotice>) -> DiagnosticsUpdate {
    match notice {
        Some(SyncNotice::Diagnostics(update)) => update,
        other => panic!("not about an open file: {other:?}"),
    }
}

fn next_closed(handle: &SyncHandle) -> ClosedFileProblems {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(SyncNotice::ClosedFile(problems)) = handle.try_notice() {
            return problems;
        }
        assert!(Instant::now() < deadline, "no word about a closed file");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_closed_file_of_the_project_reports_its_worst_problem() {
    let Ok(python) = which_python() else { return };
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("server.py");
    std::fs::write(&script, CHECKING_SERVER).unwrap();
    let setup: Setup = Box::new(move || {
        let definition = python_def("check", &python, &script, "rust", &[]);
        (vec![definition], Arc::new(|_: &Path| true))
    });
    let handle = SyncHandle::spawn(setup).unwrap();
    let (file, text) = (dir.path().join("a.rs"), Rope::from_str("x\n"));
    handle.send(SyncCommand::Open {
        path: file.clone(),
        language: "rust".into(),
        version: BufferVersion(1),
        text: text.clone(),
    });

    // The library came first and was left out.
    let mut expected = ClosedFileProblems {
        path: dir.path().join("other.rs"),
        server: "check".into(),
        worst: Some(DiagnosticSeverity::Error),
    };
    assert_eq!(next_closed(&handle), expected);

    handle.send(SyncCommand::Save { path: file, text });
    expected.worst = None;
    assert_eq!(next_closed(&handle), expected);
    handle.shutdown();
}
