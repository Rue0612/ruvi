use std::time::{Duration, Instant};

use ropey::Rope;
use serde_json::{from_value, json};

use super::*;
use crate::lsp::refactor::EditPlan;
use crate::lsp::sync::tests::{python_def, which_python};
use crate::lsp::sync::{Setup, SyncCommand, SyncHandle, SyncNotice};

/// Wants to know about Rust files, and answers a rename with an edit of
/// `main.rs` that names both paths.
const SERVER: &str = r#"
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
main = None
while True:
    m = read()
    if m is None or m.get("method") == "exit":
        break
    if m.get("method") == "initialize":
        offered = m["params"]["capabilities"]["workspace"]["fileOperations"]["willRename"]
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"capabilities": {
            "textDocumentSync": 1, "workspace": {"fileOperations": {"willRename": {
                "filters": [{"scheme": "file", "pattern": {"glob": "**/*.rs", "matches": "file"}}]
                if offered else []}}}}}})
    elif m.get("method") == "textDocument/didOpen":
        main = m["params"]["textDocument"]["uri"]
    elif m.get("method") == "workspace/willRenameFiles":
        names = [m["params"]["files"][0][k].rsplit("/", 1)[1] for k in ("oldUri", "newUri")]
        spot = {"start": {"line": 0, "character": 4}, "end": {"line": 0, "character": 7}}
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"documentChanges": [{
            "textDocument": {"uri": main, "version": None},
            "edits": [{"range": spot, "newText": " to ".join(names)}]}]}})
    elif "id" in m:
        send({"jsonrpc": "2.0", "id": m["id"], "result": None})
"#;

fn answer(handle: &SyncHandle, old: &Path, new: &str) -> RefactorOutcome {
    let rename = PathRename {
        old: old.to_path_buf(),
        new: old.with_file_name(new),
    };
    handle.send(SyncCommand::WillRename(rename.clone()));
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(SyncNotice::WillRename(answered, outcome)) = handle.try_notice() {
            assert_eq!(answered, rename);
            return outcome;
        }
        assert!(Instant::now() < deadline, "no answer");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_server_says_what_else_changes_with_the_files_it_asked_about() {
    let Ok(python) = which_python() else { return };
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("server.py"), SERVER).unwrap();
    std::fs::write(root.join("old.rs"), "").unwrap();
    std::fs::write(root.join("old.txt"), "").unwrap();
    let script = root.join("server.py");
    let setup: Setup = Box::new(move || {
        let definition = python_def("rs", &python, &script, "rust", &[]);
        (vec![definition], Arc::new(|_: &Path| true))
    });
    let handle = SyncHandle::spawn(setup).unwrap();
    let main = root.join("main.rs");
    handle.send(SyncCommand::Open {
        path: main.clone(),
        language: "rust".into(),
        version: BufferVersion(3),
        text: Rope::from_str("mod old;\n"),
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while handle.status().running.is_empty() {
        assert!(Instant::now() < deadline, "the server starts");
        std::thread::sleep(Duration::from_millis(5));
    }

    let RefactorOutcome::Edit(EditPlan {
        files, versions, ..
    }) = answer(&handle, &root.join("old.rs"), "new.rs")
    else {
        panic!("no edits");
    };
    assert_eq!(files[0].path, main);
    assert_eq!(files[0].edits[0].new_text, "old.rs to new.rs");
    assert_eq!(versions[&main], BufferVersion(3));

    // Not a file that the server asked about, and not in its folder.
    let other = answer(&handle, &root.join("old.txt"), "new.txt");
    assert_eq!(other, RefactorOutcome::Unsupported);
    let elsewhere = tempfile::tempdir().unwrap();
    let other = answer(&handle, &elsewhere.path().join("old.rs"), "new.rs");
    assert_eq!(other, RefactorOutcome::Unsupported);
    handle.shutdown();
}

#[test]
fn a_filter_names_files_folders_or_both() {
    let covered = |filter: serde_json::Value, path: &str, is_dir| {
        covers(&from_value(filter).unwrap(), Path::new(path), is_dir)
    };
    let files = json!({"scheme": "file", "pattern": {"glob": "**/*.{rs,toml}", "matches": "file"}});
    assert!(covered(files.clone(), "/w/src/a.rs", false));
    assert!(!covered(files.clone(), "/w/src/a.rs", true));
    assert!(!covered(files, "/w/src/a.md", false));
    let folders = json!({"pattern": {"glob": "**", "matches": "folder"}});
    assert!(covered(folders.clone(), "/w/src", true));
    assert!(!covered(folders, "/w/src", false));
    let any_case = json!({"pattern": {"glob": "**/*.RS", "options": {"ignoreCase": true}}});
    assert!(covered(any_case, "/w/A.rs", false));
    let remote = json!({"scheme": "untitled", "pattern": {"glob": "**"}});
    assert!(!covered(remote, "/w/a.rs", false));
}
