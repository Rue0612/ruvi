//! Formatting through a fake server that talks real LSP over stdio.
//!
//! Verifies that [`RefactorOp::Format`] turns the server's
//! `textDocument/formatting` answer into an [`EditPlan`] for the version the
//! server saw, and that a server without `documentFormattingProvider` leaves
//! the outcome `Unsupported` so the editor saves the file as it is.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ruvi_core::buffer::Buffer;

use super::FormatSettings;
use crate::lsp::edits::apply_text_edits;
use crate::lsp::manager::ServerDefinition;
use crate::lsp::refactor::{RefactorOp, RefactorOutcome, RefactorRequest};
use crate::lsp::sync::{Setup, SyncCommand, SyncHandle, SyncNotice};

const FAKE_SERVER: &str = r#"
import json, sys
formats = sys.argv[1] == "format"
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
        caps = {"positionEncoding": "utf-8", "textDocumentSync": {"openClose": True, "change": 2}}
        if formats:
            caps["documentFormattingProvider"] = True
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"capabilities": caps}})
    elif m.get("method") == "textDocument/formatting":
        send({"jsonrpc": "2.0", "id": m["id"], "result": [{
            "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 12}},
            "newText": "fn main() {}"}]})
    elif m.get("method") == "shutdown":
        send({"jsonrpc": "2.0", "id": m["id"], "result": None})
"#;

const SOURCE: &str = "fn  main(){}\n";

fn ask(mode: &'static str) -> RefactorOutcome {
    let python = ["/usr/bin/python3", "/usr/local/bin/python3", "/bin/python3"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.exists());
    let Some(python) = python else {
        // Without Python there is no fake server: nothing to check here.
        return RefactorOutcome::Unsupported;
    };
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("server.py");
    std::fs::write(&script, FAKE_SERVER).unwrap();
    let setup: Setup = Box::new(move || {
        let definition = ServerDefinition {
            name: "fake".into(),
            command: crate::lsp::ServerCommand {
                program: python,
                args: vec!["-I".into(), script.display().to_string(), mode.into()],
            },
            languages: vec!["rust".into()],
            root_markers: vec![],
            initialization_options: None,
            settings: None,
        };
        (vec![definition], Arc::new(|_: &Path| true))
    });
    let handle = SyncHandle::spawn(setup).unwrap();
    let file = dir.path().join("a.rs");
    let buf = Buffer::from_text(SOURCE);
    handle.send(SyncCommand::Open {
        path: file.clone(),
        language: "rust".into(),
        version: buf.version(),
        text: buf.rope().clone(),
    });
    handle.send(SyncCommand::Refactor(Box::new(RefactorRequest {
        id: 1,
        path: file,
        version: buf.version(),
        text: buf.rope().clone(),
        byte: 0,
        op: RefactorOp::Format(FormatSettings {
            tab_size: 4,
            insert_spaces: true,
            timeout: Duration::from_secs(5),
        }),
        diagnostics: Vec::new(),
        versions: HashMap::new(),
    })));
    let deadline = Instant::now() + Duration::from_secs(10);
    let outcome = loop {
        if let Some(SyncNotice::Refactor(reply)) = handle.try_notice() {
            break reply.outcome;
        }
        assert!(Instant::now() < deadline, "no reply in 10 s");
        std::thread::sleep(Duration::from_millis(10));
    };
    handle.shutdown();
    outcome
}

#[test]
fn the_servers_edits_become_a_plan_for_the_version_it_saw() {
    if !Path::new("/usr/bin/python3").exists()
        && !Path::new("/usr/local/bin/python3").exists()
        && !Path::new("/bin/python3").exists()
    {
        return;
    }
    let RefactorOutcome::Edit(plan) = ask("format") else {
        panic!("expected edits");
    };
    assert_eq!(plan.files.len(), 1);
    assert_eq!(
        plan.versions.len(),
        1,
        "the plan is tied to the buffer version"
    );
    let formatted = apply_text_edits(
        &ropey::Rope::from_str(SOURCE),
        &plan.files[0].edits,
        plan.encoding,
    )
    .unwrap();
    assert_eq!(String::from(formatted), "fn main() {}\n");
}

#[test]
fn a_server_that_cannot_format_leaves_the_file_alone() {
    // Attaching can fail where Python is missing, which is also `Unsupported`.
    assert_eq!(ask("none"), RefactorOutcome::Unsupported);
}
