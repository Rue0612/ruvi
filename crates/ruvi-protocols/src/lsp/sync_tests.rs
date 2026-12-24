//! Tests of the sync thread against fake language servers.

use lsp_types::TextDocumentContentChangeEvent;
use ruvi_core::buffer::{Buffer, BufferChange};
use ruvi_core::coords::ByteIdx;
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};

use super::*;
use crate::lsp::PositionEncoding;
use crate::lsp::progress::ProgressKind;

fn edit(buf: &mut Buffer, edits: Vec<(usize, usize, &str)>) {
    let edits = edits
        .into_iter()
        .map(|(s, e, t)| Edit::new(ByteIdx(s), ByteIdx(e), t))
        .collect();
    let changes = ChangeSet::from_edits(edits, buf.rope()).unwrap();
    buf.commit(Transaction::new(changes, None, None, None, TxOrigin::User))
        .unwrap();
}

/// Applies LSP events the way a server does.
fn apply(
    mut text: Rope,
    events: &[TextDocumentContentChangeEvent],
    enc: PositionEncoding,
) -> String {
    for ev in events {
        let range = ev.range.unwrap();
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

/// A language server in Python: answers `initialize` and reports one
/// warning for every document it opens, then exits on `exit`.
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

#[test]
fn server_progress_reaches_the_editor_thread_and_wakes_it() {
    // Regression: `$/progress` used to be dropped by the sync thread, so
    // the editor never showed "cargo clippy" and friends.
    let Ok(python) = which_python() else { return };
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("server.py");
    std::fs::write(&script, FAKE_SERVER).unwrap();
    let root = dir.path().to_path_buf();
    let setup: Setup = Box::new(move || {
        let definition = ServerDefinition {
            name: "fake".into(),
            command: super::super::ServerCommand {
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
    let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = Arc::clone(&wakes);
    let wake: Waker = Arc::new(move || {
        counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    });
    let handle = SyncHandle::spawn_with_waker(setup, wake).unwrap();
    let buf = Buffer::from_text("fn main() {}\n");
    handle.send(SyncCommand::Open {
        path: root.join("a.rs"),
        language: "rust".into(),
        version: buf.version(),
        text: buf.rope().clone(),
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let mut phases = Vec::new();
    while !matches!(phases.last(), Some(ProgressKind::End { .. })) {
        if let Some(SyncNotice::Progress(event)) = handle.try_notice() {
            assert_eq!(
                (event.server.as_str(), event.token.as_str()),
                ("fake", "fake/check")
            );
            phases.push(event.kind);
        } else {
            assert!(std::time::Instant::now() < deadline, "no progress in 10 s");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    // The begin (with the title) always arrives; a report may be
    // replaced by a newer one, never the begin or the end.
    assert!(matches!(&phases[0], ProgressKind::Begin { title, .. } if title == "cargo clippy"));
    assert!(wakes.load(std::sync::atomic::Ordering::SeqCst) >= phases.len());
    handle.shutdown();
}

#[test]
fn server_diagnostics_reach_the_editor_thread() {
    let Ok(python) = which_python() else { return };
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("server.py");
    std::fs::write(&script, FAKE_SERVER).unwrap();
    let root = dir.path().to_path_buf();
    let setup: Setup = Box::new(move || {
        let definition = ServerDefinition {
            name: "fake".into(),
            command: super::super::ServerCommand {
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
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let update = loop {
        if let Some(SyncNotice::Diagnostics(update)) = handle.try_notice() {
            break update;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "no diagnostics in 10 s"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(update.server, "fake");
    assert_eq!(update.path, std::path::absolute(&file).unwrap());
    assert_eq!(update.version, buf.version());
    assert_eq!(update.items[0].message, "fake warning");

    // Hover and go-to-definition on the second line, column 2.
    let text = Rope::from_str("fn main() {}\nlet x = 1;\n");
    let ask = |id, kind| {
        handle.send(SyncCommand::Nav(NavRequest {
            id,
            kind,
            path: file.clone(),
            version: buf.version(),
            text: text.clone(),
            byte: 13 + 2,
        }));
        loop {
            if let Some(SyncNotice::Nav(reply)) = handle.try_notice() {
                break reply;
            }
            assert!(std::time::Instant::now() < deadline, "no reply in 10 s");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let hover = ask(1, navigate::NavKind::Hover);
    assert_eq!(hover.id, 1);
    assert_eq!(
        hover.outcome,
        navigate::NavOutcome::Hover("line 1 col 2".into())
    );
    let def = ask(2, navigate::NavKind::Definition);
    let navigate::NavOutcome::Locations(found) = def.outcome else {
        panic!("{:?}", def.outcome);
    };
    assert_eq!((found[0].row, found[0].col), (1, 3));
    assert_eq!(found[0].preview, "let x = 1;");
    assert_eq!(
        ask(3, navigate::NavKind::References).outcome,
        navigate::NavOutcome::Unsupported,
        "the fake server has no referencesProvider"
    );
    assert_eq!(
        ask(4, navigate::NavKind::SignatureHelp).outcome,
        navigate::NavOutcome::Unsupported,
        "the fake server has no signatureHelpProvider"
    );
    handle.shutdown();
}

#[test]
fn a_server_installed_later_attaches_after_a_reload() {
    let Ok(python) = which_python() else { return };
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("server.py");
    std::fs::write(&script, FAKE_SERVER).unwrap();
    let definition = ServerDefinition {
        name: "fake".into(),
        command: super::super::ServerCommand {
            program: python,
            args: vec!["-I".into(), script.display().to_string()],
        },
        languages: vec!["rust".into()],
        root_markers: vec![],
        initialization_options: None,
        settings: None,
    };
    let setup: Setup = Box::new(|| (Vec::new(), Arc::new(|_: &Path| true)));
    let handle = SyncHandle::spawn(setup).unwrap();
    let file = dir.path().join("a.rs");
    let buf = Buffer::from_text("fn main() {}\n");
    let open = || SyncCommand::Open {
        path: file.clone(),
        language: "rust".into(),
        version: buf.version(),
        text: buf.rope().clone(),
    };
    let wait = |want: fn(&SyncNotice) -> bool| {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            match handle.try_notice() {
                Some(n) if want(&n) => return n,
                _ => {
                    assert!(std::time::Instant::now() < deadline, "no notice in 10 s");
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
    };

    // No server yet: nothing attaches.
    handle.send(open());
    handle.send(SyncCommand::Reload(vec![definition]));
    wait(|n| matches!(n, SyncNotice::Reloaded));
    // The editor announces the file again; now the server answers.
    handle.send(open());
    let SyncNotice::Diagnostics(update) = wait(|n| matches!(n, SyncNotice::Diagnostics(_))) else {
        unreachable!()
    };
    assert_eq!(update.server, "fake");

    // The server is removed: the reload stops it.
    handle.send(SyncCommand::Reload(Vec::new()));
    wait(|n| matches!(n, SyncNotice::Reloaded));
    handle.send(SyncCommand::Nav(NavRequest {
        id: 9,
        kind: navigate::NavKind::Hover,
        path: file.clone(),
        version: buf.version(),
        text: buf.rope().clone(),
        byte: 0,
    }));
    let SyncNotice::Nav(reply) = wait(|n| matches!(n, SyncNotice::Nav(_))) else {
        unreachable!()
    };
    assert_eq!(reply.outcome, navigate::NavOutcome::Unsupported);
    handle.shutdown();
}

#[test]
fn without_servers_a_question_is_answered_unsupported() {
    let setup: Setup = Box::new(|| (Vec::new(), Arc::new(|_: &Path| true)));
    let handle = SyncHandle::spawn(setup).unwrap();
    handle.send(SyncCommand::Nav(NavRequest {
        id: 7,
        kind: navigate::NavKind::Hover,
        path: PathBuf::from("/w/a.rs"),
        version: BufferVersion(1),
        text: Rope::new(),
        byte: 0,
    }));
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(SyncNotice::Nav(reply)) = handle.try_notice() {
            assert_eq!(reply.outcome, navigate::NavOutcome::Unsupported);
            break;
        }
        assert!(std::time::Instant::now() < deadline, "no reply");
        std::thread::sleep(Duration::from_millis(10));
    }
    handle.shutdown();
}

#[test]
fn rename_and_code_actions_round_trip() {
    use super::super::refactor::{RefactorOp, RefactorOutcome};
    let Ok(python) = which_python() else { return };
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("server.py");
    std::fs::write(&script, FAKE_SERVER).unwrap();
    let root = dir.path().to_path_buf();
    let setup: Setup = Box::new(move || {
        let definition = ServerDefinition {
            name: "fake".into(),
            command: super::super::ServerCommand {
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
    let buf = Buffer::from_text("fn main() {}\nlet x = 1;\n");
    handle.send(SyncCommand::Open {
        path: file.clone(),
        language: "rust".into(),
        version: buf.version(),
        text: buf.rope().clone(),
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let wait = |want: fn(&SyncNotice) -> bool| loop {
        match handle.try_notice() {
            Some(n) if want(&n) => break n,
            _ => {
                assert!(std::time::Instant::now() < deadline, "no notice in 10 s");
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    };
    // The server's warning on line 0 is known before the questions.
    wait(|n| matches!(n, SyncNotice::Diagnostics(_)));
    let ask = |id, byte, op| {
        handle.send(SyncCommand::Refactor(Box::new(RefactorRequest {
            id,
            path: file.clone(),
            version: buf.version(),
            text: buf.rope().clone(),
            byte,
            op,
            diagnostics: Vec::new(),
            versions: HashMap::new(),
        })));
        let SyncNotice::Refactor(reply) = wait(|n| matches!(n, SyncNotice::Refactor(_))) else {
            unreachable!()
        };
        assert_eq!(reply.id, id);
        reply.outcome
    };

    let RefactorOutcome::Edit(plan) = ask(1, 17, RefactorOp::Rename("y".into())) else {
        panic!("rename gave no edit");
    };
    assert_eq!(plan.files.len(), 1);
    assert_eq!(plan.files[0].edits[0].new_text, "y");
    assert_eq!(
        plan.versions.get(&std::path::absolute(&file).unwrap()),
        Some(&buf.version()),
        "the plan names the version the server saw"
    );

    // On the warning the context holds it; elsewhere it does not. The
    // disabled action is left out.
    let titles = |outcome: RefactorOutcome| match outcome {
        RefactorOutcome::Actions(items) => items.into_iter().map(|i| i.title).collect::<Vec<_>>(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        titles(ask(2, 0, RefactorOp::ListActions { end: 0 })),
        ["fix 1"]
    );
    assert_eq!(
        titles(ask(3, 20, RefactorOp::ListActions { end: 20 })),
        ["fix 0"]
    );
    let RefactorOutcome::Actions(items) = ask(4, 0, RefactorOp::ListActions { end: 0 }) else {
        panic!()
    };
    let RefactorOutcome::Edit(plan) = ask(5, 0, RefactorOp::RunAction(Box::new(items[0].clone())))
    else {
        panic!("the action gave no edit");
    };
    assert_eq!(plan.files[0].edits[0].new_text, "// ");
    handle.shutdown();
}
fn which_python() -> Result<PathBuf, ()> {
    ["/usr/bin/python3", "/usr/local/bin/python3", "/bin/python3"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.exists())
        .ok_or(())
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
