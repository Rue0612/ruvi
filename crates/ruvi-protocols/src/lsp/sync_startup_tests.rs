//! Tests for background server startup, initialize timeout, deduplication,
//! pending document snapshots, and reload cancellation.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use lsp_types::TextDocumentContentChangeEvent;
use ropey::Rope;
use ruvi_core::buffer::{Buffer, BufferChange};
use ruvi_core::coords::ByteIdx;
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};

use super::tests::{python_def, which_python};
use super::*;
use crate::lsp::PositionEncoding;
use crate::lsp::manager::StartOutcome;

fn apply(
    mut text: Rope,
    events: &[TextDocumentContentChangeEvent],
    enc: PositionEncoding,
) -> String {
    for ev in events {
        let TextDocumentContentChangeEvent::TextDocumentContentChangePartial(ev) = ev else {
            panic!("a whole document where a range was expected");
        };
        let range = ev.range;
        let r = super::super::position::range_to_bytes(&text, range, enc);
        let start = text.byte_to_char(r.start);
        let end = text.byte_to_char(r.end);
        text.remove(start..end);
        text.insert(start, &ev.text);
    }
    text.to_string()
}

#[test]
fn events_replay_to_the_current_text_for_every_encoding() {
    for enc in [
        PositionEncoding::Utf8,
        PositionEncoding::Utf16,
        PositionEncoding::Utf32,
    ] {
        let mut buf = Buffer::from_text("héllo 😀 wörld\nsecond line\nthird");
        let v0 = buf.version();
        let start = buf.rope().clone();
        edit(&mut buf, vec![(0, 1, "H"), (15, 20, "WÖRLD!")]);
        edit(&mut buf, vec![(0, 0, "new\n")]);
        edit(&mut buf, vec![(30, 36, "")]);
        let changes: Vec<BufferChange> = buf.changes_since(v0).unwrap().cloned().collect();
        let events = content_changes(&changes, enc);
        assert_eq!(
            apply(start, &events, enc),
            buf.rope().to_string(),
            "{enc:?}"
        );
    }
}

#[test]
fn no_op_edits_send_nothing() {
    let mut buf = Buffer::from_text("abc");
    let v0 = buf.version();
    edit(&mut buf, vec![(1, 1, "x")]);
    let changes: Vec<BufferChange> = buf.changes_since(v0).unwrap().cloned().collect();
    assert_eq!(content_changes(&changes, PositionEncoding::Utf8).len(), 1);
    assert_eq!(content_changes(&[], PositionEncoding::Utf8), [] as [_; 0]);
}

/// A language server in Python: answers `initialize` and reports one
/// warning for every document it opens, then exits on `exit`.
pub(super) const FAKE_SERVER: &str = r#"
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
            "hoverProvider": True, "definitionProvider": True,
            "renameProvider": True, "codeActionProvider": True}}})
    elif m.get("method") == "textDocument/rename":
        uri = m["params"]["textDocument"]["uri"]
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"documentChanges": [{
            "textDocument": {"uri": uri, "version": None},
            "edits": [{"range": {"start": {"line": 1, "character": 4}, "end": {"line": 1, "character": 5}},
                       "newText": m["params"]["newName"]}]}]}})
    elif m.get("method") == "textDocument/codeAction":
        uri = m["params"]["textDocument"]["uri"]
        n = len(m["params"]["context"]["diagnostics"])
        send({"jsonrpc": "2.0", "id": m["id"], "result": [
            {"title": "fix %d" % n, "kind": "quickfix", "edit": {"changes": {uri: [
                {"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}},
                 "newText": "// "}]}}},
            {"title": "off", "disabled": {"reason": "no"}}]})
    elif m.get("method") == "textDocument/hover":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"contents": {"kind": "markdown",
            "value": "line %d col %d" % (m["params"]["position"]["line"], m["params"]["position"]["character"])}}})
    elif m.get("method") == "textDocument/definition":
        send({"jsonrpc": "2.0", "id": m["id"], "result": [{"uri": m["params"]["textDocument"]["uri"],
            "range": {"start": {"line": 1, "character": 3}, "end": {"line": 1, "character": 4}}}]})
    elif m.get("method") == "shutdown":
        send({"jsonrpc": "2.0", "id": m["id"], "result": None})
    elif m.get("method") == "textDocument/didOpen":
        d = m["params"]["textDocument"]
        for value in ({"kind": "begin", "title": "cargo clippy", "percentage": 0},
                      {"kind": "report", "message": "1/2", "percentage": 50},
                      {"kind": "end"}):
            send({"jsonrpc": "2.0", "method": "$/progress",
                  "params": {"token": "fake/check", "value": value}})
        send({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": {
            "uri": d["uri"], "diagnostics": [{"range": {"start": {"line": 0, "character": 0},
            "end": {"line": 0, "character": 2}}, "severity": 2, "message": "fake warning"}]}})
"#;

/// Configurable fake server in Python: `args = [init_delay, shutdown_delay, log_path?]`.
pub(super) const TIMED_SERVER: &str = r#"
import json, os, sys, time
init_delay = float(sys.argv[1]) if len(sys.argv) > 1 else 0.0
shutdown_delay = float(sys.argv[2]) if len(sys.argv) > 2 else 0.0
log_path = sys.argv[3] if len(sys.argv) > 3 else None
def log(line):
    if log_path:
        with open(log_path, "a") as f:
            f.write(line + "\n")
log(f"START {os.getpid()}")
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
    method = m.get("method")
    if method == "initialize":
        if init_delay > 0:
            time.sleep(init_delay)
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"capabilities": {
            "positionEncoding": "utf-8", "textDocumentSync": {"openClose": True, "change": 2},
            "hoverProvider": True, "completionProvider": {}}}})
    elif method == "textDocument/hover":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"contents": {"kind": "markdown", "value": "ok"}}})
    elif method == "textDocument/completion":
        send({"jsonrpc": "2.0", "id": m["id"], "result": [{"label": "fast_item"}]})
    elif method == "shutdown":
        if shutdown_delay > 0:
            time.sleep(shutdown_delay)
        send({"jsonrpc": "2.0", "id": m["id"], "result": None})
    elif method == "textDocument/didOpen":
        d = m["params"]["textDocument"]
        log(f"OPEN {d['uri']} {d['version']}")
        send({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": {
            "uri": d["uri"], "version": d["version"], "diagnostics": [{"range": {"start": {"line": 0, "character": 0},
            "end": {"line": 0, "character": 1}}, "severity": 2, "message": d["text"]}]}})
    elif method == "textDocument/didChange":
        d = m["params"]["textDocument"]
        send({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": {
            "uri": d["uri"], "version": d["version"], "diagnostics": [{"range": {"start": {"line": 0, "character": 0},
            "end": {"line": 0, "character": 1}}, "severity": 2, "message": "changed"}]}})
"#;

fn edit(buf: &mut Buffer, edits: Vec<(usize, usize, &str)>) {
    let edits = edits
        .into_iter()
        .map(|(s, e, t)| Edit::new(ByteIdx(s), ByteIdx(e), t))
        .collect();
    let changes = ChangeSet::from_edits(edits, buf.rope()).unwrap();
    buf.commit(Transaction::new(changes, None, None, None, TxOrigin::User))
        .unwrap();
}

/// Fake server that records its PID to `sys.argv[1]` and never replies to `initialize`.
const HANGING_SERVER: &str = r#"
import os, sys, time
with open(sys.argv[1], "a") as f:
    f.write(f"{os.getpid()}\n")
    f.flush()
while True:
    time.sleep(10)
"#;

#[cfg(unix)]
fn process_is_alive(pid: i32) -> bool {
    let proc_stat = PathBuf::from(format!("/proc/{pid}/stat"));
    if let Ok(stat) = std::fs::read_to_string(&proc_stat) {
        // A zombie process (`Z`) has already been killed and is just awaiting reap.
        if let Some(after_comm) = stat.rsplit_once(')') {
            return !after_comm.1.trim_start().starts_with('Z');
        }
    }
    false
}

#[cfg(unix)]
fn wait_for_process_exit(pid: i32) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while process_is_alive(pid) {
        assert!(
            Instant::now() < deadline,
            "child process {pid} was not terminated"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn wait_for_pid_file(path: &Path) -> Vec<i32> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(content) = std::fs::read_to_string(path) {
            let pids: Vec<i32> = content
                .lines()
                .filter_map(|line| line.trim().parse().ok())
                .collect();
            if !pids.is_empty() {
                return pids;
            }
        }
        assert!(Instant::now() < deadline, "server never wrote its PID");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[tokio::test]
async fn hanging_server_times_out_records_failure_and_kills_child() {
    let Ok(python) = which_python() else { return };
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("hang.py");
    let pid_file = dir.path().join("pids.txt");
    std::fs::write(&script, HANGING_SERVER).unwrap();

    let def = ServerDefinition {
        name: "hang".into(),
        command: super::super::ServerCommand {
            program: python,
            args: vec![
                "-I".into(),
                script.display().to_string(),
                pid_file.display().to_string(),
            ],
        },
        languages: vec!["python".into()],
        root_markers: vec![],
        initialization_options: None,
        settings: None,
    };
    let (mut manager, _events) = LspManager::new(vec![def], Arc::new(|_: &Path| true));
    manager.set_initialize_timeout(Duration::from_millis(150));

    let file = dir.path().join("a.py");
    std::fs::write(&file, "x = 1\n").unwrap();

    let started = Instant::now();
    let outcomes = manager.attach_for_test(&file, "python").await;
    let elapsed = started.elapsed();
    assert!(
        matches!(&outcomes[..], [StartOutcome::Failed(_, why)] if why.contains("initialize")),
        "expected initialize timeout failure, got {outcomes:?}"
    );
    assert!(
        elapsed < Duration::from_secs(2),
        "initialize timeout took too long: {elapsed:?}"
    );

    let pids = wait_for_pid_file(&pid_file);
    assert_eq!(pids.len(), 1);
    #[cfg(unix)]
    wait_for_process_exit(pids[0]);

    // Failure is recorded: a second attach fails immediately without spawning.
    let again = manager.attach_for_test(&file, "python").await;
    assert!(matches!(&again[..], [StartOutcome::CachedFailure]));
    let pids_after: Vec<i32> = std::fs::read_to_string(&pid_file)
        .unwrap()
        .lines()
        .filter_map(|l| l.trim().parse().ok())
        .collect();
    assert_eq!(pids_after.len(), 1, "recorded failure must not respawn");
}

#[test]
fn opening_multiple_files_in_same_workspace_deduplicates_startup() {
    let Ok(python) = which_python() else { return };
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("timed.py");
    let log_file = dir.path().join("log.txt");
    std::fs::write(&script, TIMED_SERVER).unwrap();
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(&ws).unwrap();

    let log_arg = log_file.clone();
    let setup: Setup = Box::new(move || {
        let def = python_def(
            "slow",
            &python,
            &script,
            "python",
            &["0.3", "0", &log_arg.display().to_string()],
        );
        (vec![def], Arc::new(|_: &Path| true))
    });

    let handle = SyncHandle::spawn(setup).unwrap();
    let a = ws.join("a.py");
    let b = ws.join("b.py");
    let buf = Buffer::from_text("x = 1\n");
    for path in [&a, &b] {
        handle.send(SyncCommand::Open {
            path: path.clone(),
            language: "python".into(),
            version: buf.version(),
            text: buf.rope().clone(),
        });
    }

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut seen = Vec::new();
    while seen.len() < 2 {
        if let Some(SyncNotice::Diagnostics(u)) = handle.try_notice() {
            seen.push(u.path);
        } else {
            assert!(
                Instant::now() < deadline,
                "did not receive diagnostics for both files"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    let log = std::fs::read_to_string(&log_file).unwrap();
    let starts = log.lines().filter(|l| l.starts_with("START ")).count();
    assert_eq!(starts, 1, "expected 1 server start, log:\n{log}");
    handle.shutdown();
}

#[test]
fn edits_and_save_while_starting_deliver_latest_snapshot_and_close_skips_did_open() {
    let Ok(python) = which_python() else { return };
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("timed.py");
    let log_file = dir.path().join("log.txt");
    std::fs::write(&script, TIMED_SERVER).unwrap();
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(&ws).unwrap();

    let log_arg = log_file.clone();
    let setup: Setup = Box::new(move || {
        let def = python_def(
            "slow",
            &python,
            &script,
            "python",
            &["0.35", "0", &log_arg.display().to_string()],
        );
        (vec![def], Arc::new(|_: &Path| true))
    });

    let handle = SyncHandle::spawn(setup).unwrap();
    let edited = ws.join("edited.py");
    let closed = ws.join("closed.py");
    let mut buf = Buffer::from_text("hello");
    let v0 = buf.version();

    handle.send(SyncCommand::Open {
        path: edited.clone(),
        language: "python".into(),
        version: v0,
        text: buf.rope().clone(),
    });
    handle.send(SyncCommand::Open {
        path: closed.clone(),
        language: "python".into(),
        version: v0,
        text: buf.rope().clone(),
    });

    // Edit and save `edited.py`, and close `closed.py`, before the server finishes starting.
    edit(&mut buf, vec![(5, 5, " world")]);
    let changes: Vec<BufferChange> = buf.changes_since(v0).unwrap().cloned().collect();
    let v1 = buf.version();
    handle.send(SyncCommand::Change {
        path: edited.clone(),
        version: v1,
        update: DocUpdate::Incremental(changes),
    });
    handle.send(SyncCommand::Save {
        path: edited.clone(),
        text: ropey::Rope::from_str("hello world!"),
    });
    handle.send(SyncCommand::Close { path: closed });

    let deadline = Instant::now() + Duration::from_secs(10);
    let diag = loop {
        if let Some(SyncNotice::Diagnostics(u)) = handle.try_notice() {
            break u;
        }
        assert!(Instant::now() < deadline, "no diagnostics from slow server");
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(diag.path, std::path::absolute(&edited).unwrap());
    assert_eq!(diag.version, v1);
    assert_eq!(
        diag.items[0].message,
        lsp_types::Message::from("hello world!".to_owned())
    );

    let log = std::fs::read_to_string(&log_file).unwrap();
    let opened: Vec<&str> = log.lines().filter(|l| l.starts_with("OPEN ")).collect();
    assert_eq!(
        opened.len(),
        1,
        "closed file must not receive didOpen:\n{log}"
    );
    assert!(opened[0].contains("edited.py"), "unexpected log:\n{log}");
    handle.shutdown();
}

#[test]
fn reload_aborts_in_flight_startup_and_kills_child() {
    let Ok(python) = which_python() else { return };
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("hang.py");
    let pid_file = dir.path().join("pids.txt");
    std::fs::write(&script, HANGING_SERVER).unwrap();

    let pid_arg = pid_file.clone();
    let setup: Setup = Box::new(move || {
        let def = python_def(
            "hang",
            &python,
            &script,
            "python",
            &[&pid_arg.display().to_string()],
        );
        (vec![def], Arc::new(|_: &Path| true))
    });

    let handle = SyncHandle::spawn(setup).unwrap();
    handle.send(SyncCommand::Open {
        path: dir.path().join("a.py"),
        language: "python".into(),
        version: ruvi_core::tx::BufferVersion(1),
        text: ropey::Rope::from_str("x = 1\n"),
    });
    let pids = wait_for_pid_file(&pid_file);
    assert_eq!(pids.len(), 1);

    handle.send(SyncCommand::Reload(Vec::new()));
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(SyncNotice::Reloaded) = handle.try_notice() {
            break;
        }
        assert!(Instant::now() < deadline, "no Reloaded notice");
        std::thread::sleep(Duration::from_millis(10));
    }
    #[cfg(unix)]
    wait_for_process_exit(pids[0]);
    handle.shutdown();
}
