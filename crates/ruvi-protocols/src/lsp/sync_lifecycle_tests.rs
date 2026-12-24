//! Tests for [`SyncHandle::status`] and [`SyncCommand::Restart`].

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ruvi_core::buffer::Buffer;

use super::{Setup, SyncCommand, SyncHandle};
use crate::lsp::{ServerCommand, ServerDefinition};

const MINIMAL_LSP: &str = r#"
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
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"capabilities": {"textDocumentSync": 1}}})
    elif m.get("method") == "shutdown":
        send({"jsonrpc": "2.0", "id": m["id"], "result": None})
"#;

fn which_python() -> Result<PathBuf, ()> {
    ["/usr/bin/python3", "/usr/local/bin/python3", "/bin/python3"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.exists())
        .ok_or(())
}

#[test]
fn status_reports_running_and_restart_stops_and_reattaches() {
    let Ok(python) = which_python() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let script = tmp.path().join("fake_lsp.py");
    std::fs::write(&script, MINIMAL_LSP).unwrap();
    let root = tmp.path().join("proj");
    std::fs::create_dir(&root).unwrap();
    let setup: Setup = Box::new(move || {
        let definition = ServerDefinition {
            name: "fake".into(),
            command: ServerCommand {
                program: python,
                args: vec![script.to_string_lossy().into_owned()],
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
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while handle.status().running.is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let st = handle.status();
    assert_eq!(st.running.len(), 1);
    assert_eq!(st.running[0].0.name, "fake");
    assert_eq!(st.running[0].1, 1);

    handle.send(SyncCommand::Restart(Some("fake".into())));
    while !handle.status().running.is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(handle.status().running.len(), 0);

    handle.send(SyncCommand::Open {
        path: file,
        language: "rust".into(),
        version: buf.version(),
        text: buf.rope().clone(),
    });
    while handle.status().running.is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(handle.status().running.len(), 1);
    handle.shutdown();
}
