//! Tests of the sync thread against fake language servers.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use ropey::Rope;
use ruvi_core::buffer::Buffer;
use ruvi_core::coords::ByteIdx;
use ruvi_core::tx::{BufferVersion, ChangeSet, Edit, Transaction, TxOrigin};

use super::startup_tests::{FAKE_SERVER, TIMED_SERVER};
use super::*;
use crate::lsp::complete::CompletionRequest;
use crate::lsp::diagnostics::message_text;
use crate::lsp::manager::StartOutcome;
use crate::lsp::navigate::{self, NavRequest};
use crate::lsp::progress::ProgressKind;
use crate::lsp::refactor::RefactorRequest;

pub(in crate::lsp) fn python_def(
    name: &str,
    python: &Path,
    script: &Path,
    language: &str,
    extra_args: &[&str],
) -> ServerDefinition {
    let mut args = vec!["-I".into(), script.display().to_string()];
    args.extend(extra_args.iter().map(|s| (*s).to_owned()));
    ServerDefinition {
        name: name.into(),
        command: super::super::ServerCommand {
            program: python.to_path_buf(),
            args,
        },
        languages: vec![language.into()],
        root_markers: vec![],
        initialization_options: None,
        settings: None,
    }
}

fn edit(buf: &mut Buffer, edits: Vec<(usize, usize, &str)>) {
    let edits = edits
        .into_iter()
        .map(|(s, e, t)| Edit::new(ByteIdx(s), ByteIdx(e), t))
        .collect();
    let changes = ChangeSet::from_edits(edits, buf.rope()).unwrap();
    buf.commit(Transaction::new(changes, None, None, None, TxOrigin::User))
        .unwrap();
}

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
        (
            vec![python_def("fake", &python, &script, "rust", &[])],
            Arc::new(|_: &Path| true),
        )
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
        (
            vec![python_def("fake", &python, &script, "rust", &[])],
            Arc::new(|_: &Path| true),
        )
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
    assert_eq!(message_text(&update.items[0].message), "fake warning");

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
    let definition = python_def("fake", &python, &script, "rust", &[]);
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
        (
            vec![python_def("fake", &python, &script, "rust", &[])],
            Arc::new(|_: &Path| true),
        )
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
pub(in crate::lsp) fn which_python() -> Result<PathBuf, ()> {
    ["/usr/bin/python3", "/usr/local/bin/python3", "/bin/python3"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.exists())
        .ok_or(())
}

#[test]
fn opening_a_slow_server_does_not_stall_an_already_running_server() {
    let Ok(python) = which_python() else { return };
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("timed_server.py");
    std::fs::write(&script, TIMED_SERVER).unwrap();
    let (ws_fast, ws_slow) = (dir.path().join("fast"), dir.path().join("slow"));
    std::fs::create_dir_all(&ws_fast).unwrap();
    std::fs::create_dir_all(&ws_slow).unwrap();

    let setup: Setup = Box::new(move || {
        let fast = python_def("fast", &python, &script, "rust", &["0", "0"]);
        let slow = python_def("slow", &python, &script, "python", &["1.5", "0"]);
        (vec![fast, slow], Arc::new(|_: &Path| true))
    });
    let handle = SyncHandle::spawn(setup).unwrap();
    let fast_file = ws_fast.join("a.rs");
    let mut buf = Buffer::from_text("fn main() {}\n");
    handle.send(SyncCommand::Open {
        path: fast_file.clone(),
        language: "rust".into(),
        version: buf.version(),
        text: buf.rope().clone(),
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(SyncNotice::Diagnostics(u)) = handle.try_notice()
            && u.server == "fast"
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "fast server did not attach"
        );
        std::thread::sleep(Duration::from_millis(5));
    }

    // Open a file whose server takes 1.5s to initialize, then immediately exercise
    // Change, publishDiagnostics, Nav, and Completion on the fast server.
    let started = std::time::Instant::now();
    handle.send(SyncCommand::Open {
        path: ws_slow.join("b.py"),
        language: "python".into(),
        version: buf.version(),
        text: buf.rope().clone(),
    });
    let v0 = buf.version();
    edit(&mut buf, vec![(0, 0, "// ")]);
    handle.send(SyncCommand::Change {
        path: fast_file.clone(),
        version: buf.version(),
        update: DocUpdate::Incremental(buf.changes_since(v0).unwrap().cloned().collect()),
    });
    handle.send(SyncCommand::Nav(NavRequest {
        id: 1,
        kind: navigate::NavKind::Hover,
        path: fast_file.clone(),
        version: buf.version(),
        text: buf.rope().clone(),
        byte: 0,
    }));
    handle.send(SyncCommand::Completion(CompletionRequest {
        id: 2,
        path: fast_file,
        version: buf.version(),
        text: buf.rope().clone(),
        byte: 0,
        trigger: None,
    }));
    let (mut got_nav, mut got_comp, mut got_diag) = (false, false, false);
    while !(got_nav && got_comp && got_diag) {
        match handle.try_notice() {
            Some(SyncNotice::Nav(r)) => {
                assert_eq!(r.outcome, navigate::NavOutcome::Hover("ok".into()));
                got_nav = true;
            }
            Some(SyncNotice::Completion(_)) => got_comp = true,
            Some(SyncNotice::Diagnostics(u))
                if u.server == "fast" && message_text(&u.items[0].message) == "changed" =>
            {
                got_diag = true;
            }
            _ => {
                assert!(
                    std::time::Instant::now() < deadline,
                    "timed out waiting for fast server"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
    let elapsed = started.elapsed();
    eprintln!(
        "[timing] fast server Change+Diagnostics+Nav+Completion while slow server starts: {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_millis(750),
        "fast server was stalled by slow server startup: {elapsed:?}"
    );
    handle.shutdown();
}

#[tokio::test]
async fn stop_all_shuts_down_multiple_servers_concurrently() {
    let Ok(python) = which_python() else { return };
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("timed_server.py");
    std::fs::write(&script, TIMED_SERVER).unwrap();
    let (mut defs, mut files) = (Vec::new(), Vec::new());
    for i in 0..3 {
        let ws = dir.path().join(format!("ws{i}"));
        std::fs::create_dir_all(&ws).unwrap();
        let file = ws.join("a.txt");
        std::fs::write(&file, "x").unwrap();
        let lang = format!("lang{i}");
        defs.push(python_def(
            &format!("srv{i}"),
            &python,
            &script,
            &lang,
            &["0", "0.4"],
        ));
        files.push((file, lang));
    }
    let (mut manager, _events) = LspManager::new(defs, Arc::new(|_: &Path| true));
    for (file, lang) in &files {
        let outcomes = manager.attach_for_test(file, lang).await;
        assert!(matches!(outcomes.as_slice(), [StartOutcome::Attached(..)]));
    }
    let started = std::time::Instant::now();
    manager.stop_all().await;
    let elapsed = started.elapsed();
    eprintln!("[timing] stop_all for 3 servers (400ms shutdown each): {elapsed:?}");
    assert!(
        elapsed < Duration::from_millis(900),
        "stop_all took {elapsed:?}, expected concurrent shutdown (< 900ms)"
    );
}
