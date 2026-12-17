//! Completion through a fake server that talks real LSP over stdio.
//!
//! Verifies that a [`CompletionRequest`] reaches a server that offers
//! completion, that the entries come back in the server's order with the
//! trigger context it was given, and that a file no server is attached to
//! is answered `Unsupported` (so the editor shows no menu).

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ropey::Rope;
use ruvi_core::buffer::Buffer;

use crate::lsp::complete::{CompletionOutcome, CompletionReply, CompletionRequest};
use crate::lsp::manager::ServerDefinition;
use crate::lsp::sync::{Setup, SyncCommand, SyncHandle, SyncNotice};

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
while True:
    m = read()
    if m is None or m.get("method") == "exit":
        break
    if m.get("method") == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"capabilities": {
            "positionEncoding": "utf-8", "textDocumentSync": {"openClose": True, "change": 2},
            "completionProvider": {"triggerCharacters": ["."]}}}})
    elif m.get("method") == "textDocument/completion":
        p = m["params"]
        kind = p["context"]["triggerKind"]
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"isIncomplete": True, "items": [
            {"label": "zeta", "sortText": "1"},
            {"label": "alpha %d %d" % (kind, p["position"]["character"]), "sortText": "0"}]}})
    elif m.get("method") == "shutdown":
        send({"jsonrpc": "2.0", "id": m["id"], "result": None})
"#;

fn python() -> Option<std::path::PathBuf> {
    ["python3", "python"].iter().find_map(|name| which(name))
}

fn which(name: &str) -> Option<std::path::PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

fn wait_reply(handle: &SyncHandle) -> CompletionReply {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(SyncNotice::Completion(reply)) = handle.try_notice() {
            return reply;
        }
        assert!(Instant::now() < deadline, "no reply in 10 s");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn entries_come_back_in_the_servers_order_with_the_trigger_context() {
    // Why: the menu shows the server's order, and `.` must be sent as a
    // trigger character (kind 2) while typing a word is a plain invoke (1).
    let Some(python) = python() else { return };
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("server.py");
    std::fs::write(&script, FAKE_SERVER).unwrap();
    let root = dir.path().to_path_buf();
    let setup: Setup = Box::new(move || {
        let definition = ServerDefinition {
            name: "fake".into(),
            command: crate::lsp::ServerCommand {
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
    let handle = SyncHandle::spawn(setup).unwrap();
    let file = root.join("a.rs");
    let buf = Buffer::from_text("fn main() {}\n");
    handle.send(SyncCommand::Open {
        path: file.clone(),
        language: "rust".into(),
        version: buf.version(),
        text: buf.rope().clone(),
    });
    let ask = |id, trigger| {
        handle.send(SyncCommand::Completion(CompletionRequest {
            id,
            path: file.clone(),
            version: buf.version(),
            text: Rope::from_str("fn main() {}\n"),
            byte: 3,
            trigger,
        }));
        wait_reply(&handle)
    };
    // The file may not be attached yet when the first question arrives.
    let mut reply = ask(1, None);
    let deadline = Instant::now() + Duration::from_secs(10);
    while reply.outcome == CompletionOutcome::Unsupported && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
        reply = ask(1, None);
    }
    let CompletionOutcome::Items {
        entries,
        incomplete,
        ..
    } = reply.outcome
    else {
        panic!("{:?}", reply.outcome);
    };
    assert!(incomplete);
    let labels: Vec<_> = entries.iter().map(|e| e.label.as_str()).collect();
    assert_eq!(labels, ["alpha 1 3", "zeta"]);

    let CompletionOutcome::Items { entries, .. } = ask(2, Some('.')).outcome else {
        panic!("no items");
    };
    assert_eq!(entries[0].label, "alpha 2 3");
    handle.shutdown();
}

#[test]
fn a_file_without_a_server_is_answered_unsupported() {
    // Why: the editor shows no menu and sends no more questions for a file
    // nothing is attached to.
    let setup: Setup = Box::new(|| (Vec::new(), Arc::new(|_: &Path| true)));
    let handle = SyncHandle::spawn(setup).unwrap();
    handle.send(SyncCommand::Completion(CompletionRequest {
        id: 7,
        path: "/nowhere/a.rs".into(),
        version: Buffer::from_text("x").version(),
        text: Rope::from_str("x"),
        byte: 1,
        trigger: None,
    }));
    let reply = wait_reply(&handle);
    assert_eq!(
        (reply.id, reply.outcome),
        (7, CompletionOutcome::Unsupported)
    );
    handle.shutdown();
}
