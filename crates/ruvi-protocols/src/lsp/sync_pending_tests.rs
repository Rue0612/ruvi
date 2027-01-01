//! Questions asked while some of a file's servers are still starting.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use ropey::Rope;
use ruvi_core::tx::BufferVersion;

use super::startup_tests::{FAKE_SERVER, TIMED_SERVER};
use super::tests::{python_def, which_python};
use super::*;
use crate::lsp::complete::{CompletionOutcome, CompletionRequest};
use crate::lsp::lines::LinesRequest;
use crate::lsp::navigate::{NavKind, NavOutcome, NavRequest};
use crate::lsp::sync_pending::{PendingDoc, Question};

const VERSION: BufferVersion = BufferVersion(1);
const TEXT: &str = "abc\n";

/// Starts two servers for one file, `slow` listed first and half a second
/// late, and returns once only `fast`, which has no completion, is attached.
fn slow_and_fast(dir: &std::path::Path) -> Option<(SyncHandle, PathBuf)> {
    let python = which_python().ok()?;
    let (slow, fast) = (dir.join("slow.py"), dir.join("fast.py"));
    std::fs::write(&slow, TIMED_SERVER).unwrap();
    std::fs::write(&fast, FAKE_SERVER).unwrap();
    let setup: Setup = Box::new(move || {
        let definitions = vec![
            python_def("slow", &python, &slow, "rust", &["0.5"]),
            python_def("fast", &python, &fast, "rust", &[]),
        ];
        (definitions, Arc::new(|_: &std::path::Path| true))
    });
    let handle = SyncHandle::spawn(setup).unwrap();
    let file = dir.join("a.rs");
    handle.send(SyncCommand::Open {
        path: file.clone(),
        language: "rust".into(),
        version: VERSION,
        text: Rope::from_str(TEXT),
    });
    wait_for(&handle, |notice| match notice {
        SyncNotice::Diagnostics(update) => {
            assert_eq!(update.server, "fast", "the slow server came first");
            Some(())
        }
        _ => None,
    });
    Some((handle, file))
}

fn wait_for<T>(handle: &SyncHandle, mut found: impl FnMut(SyncNotice) -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(value) = handle.try_notice().and_then(&mut found) {
            return value;
        }
        assert!(Instant::now() < deadline, "no answer in 10 s");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn hover(handle: &SyncHandle, path: PathBuf) -> NavOutcome {
    handle.send(SyncCommand::Nav(NavRequest {
        id: 1,
        kind: NavKind::Hover,
        path,
        version: VERSION,
        text: Rope::from_str(TEXT),
        byte: 0,
    }));
    wait_for(handle, |notice| match notice {
        SyncNotice::Nav(reply) => Some(reply.outcome),
        _ => None,
    })
}

/// Regression: the fast server answered "unsupported", and the editor then
/// never asked for completion in that file again.
#[test]
fn completion_waits_for_a_starting_server_when_no_other_offers_it() {
    let dir = tempfile::tempdir().unwrap();
    let Some((handle, path)) = slow_and_fast(dir.path()) else {
        return;
    };
    handle.send(SyncCommand::Completion(CompletionRequest {
        id: 1,
        path,
        version: VERSION,
        text: Rope::from_str(TEXT),
        byte: 0,
        trigger: None,
    }));
    let outcome = wait_for(&handle, |notice| match notice {
        SyncNotice::Completion(reply) => Some(reply.outcome),
        _ => None,
    });
    assert!(
        matches!(&outcome, CompletionOutcome::Items { entries, .. } if entries.len() == 1),
        "{outcome:?}"
    );
    handle.shutdown();
}

/// The answer comes from the first server in the configured order, both for
/// a question asked during the startup and for one asked after it.
#[test]
fn servers_answer_in_the_configured_order_whichever_starts_first() {
    let dir = tempfile::tempdir().unwrap();
    let Some((handle, path)) = slow_and_fast(dir.path()) else {
        return;
    };
    let slow = NavOutcome::Hover("ok".into());
    assert_eq!(hover(&handle, path.clone()), slow, "asked during startup");
    assert_eq!(hover(&handle, path), slow, "asked after it");
    handle.shutdown();
}

/// Why: two splits of one file show two ranges, and both wait for the server.
#[test]
fn waiting_hint_questions_keep_every_range_of_the_newest_text() {
    let (tx, _rx) = std::sync::mpsc::channel();
    let notices = Notifier {
        tx,
        wake: Arc::new(|| {}),
    };
    let mut doc = PendingDoc {
        language: "rust".into(),
        version: VERSION,
        text: Rope::from_str(TEXT),
        servers: Vec::new(),
        questions: Vec::new(),
    };
    let mut ask = |version: u64, lines: std::ops::Range<usize>| {
        let request = LinesRequest {
            path: PathBuf::from("a.rs"),
            version: BufferVersion(version),
            text: Rope::from_str(TEXT),
            lines,
        };
        doc.queue(Question::InlayHints(request, notices.clone()));
        doc.questions
            .iter()
            .filter_map(|q| match q {
                Question::InlayHints(r, _) => Some((r.lines.start, r.lines.end)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(ask(1, 0..10), [(0, 10)]);
    assert_eq!(ask(1, 50..60), [(0, 10), (50, 60)]);
    assert_eq!(ask(1, 0..10), [(50, 60), (0, 10)]);
    assert_eq!(ask(2, 0..10), [(0, 10)]);
}
