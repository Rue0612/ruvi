//! Tests for [`SyncHandle::status`] and [`SyncCommand::Restart`].

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ropey::Rope;
use ruvi_core::tx::BufferVersion;

use super::startup_tests::TIMED_SERVER;
use super::tests::{python_def, which_python};
use super::{LspStatus, Setup, SyncCommand, SyncHandle, SyncNotice};
use crate::lsp::complete::CompletionRequest;

const SERVER: &str = "timed";
const VERSION: BufferVersion = BufferVersion(1);

/// Opens a file whose only server takes `delay` seconds to start.
fn open_with_server(dir: &Path, delay: &'static str) -> Option<(SyncHandle, PathBuf)> {
    let python = which_python().ok()?;
    let script = dir.join("server.py");
    std::fs::write(&script, TIMED_SERVER).unwrap();
    let setup: Setup = Box::new(move || {
        let definition = python_def(SERVER, &python, &script, "rust", &[delay]);
        (vec![definition], Arc::new(|_: &Path| true))
    });
    let handle = SyncHandle::spawn(setup).unwrap();
    let file = dir.join("a.rs");
    announce(&handle, &file);
    Some((handle, file))
}

fn announce(handle: &SyncHandle, file: &Path) {
    handle.send(SyncCommand::Open {
        path: file.to_path_buf(),
        language: "rust".into(),
        version: VERSION,
        text: Rope::from_str("fn main() {}\n"),
    });
}

fn wait_status(handle: &SyncHandle, wanted: impl Fn(&LspStatus) -> bool) -> LspStatus {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let status = handle.status();
        if wanted(&status) {
            return status;
        }
        assert!(Instant::now() < deadline, "still {status:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn status_follows_a_server_through_start_restart_and_start_again() {
    let tmp = tempfile::tempdir().unwrap();
    let Some((handle, file)) = open_with_server(tmp.path(), "0.2") else {
        return;
    };
    let starting = wait_status(&handle, |s| !s.starting.is_empty());
    assert_eq!(starting.starting[0].name, SERVER);
    assert_eq!(starting.running, []);

    let running = wait_status(&handle, |s| !s.running.is_empty());
    assert_eq!(
        (running.running[0].0.name.as_str(), running.running[0].1),
        (SERVER, 1)
    );
    assert_eq!(running.starting, []);

    handle.send(SyncCommand::Restart(Some("another".into())));
    handle.send(SyncCommand::Restart(Some(SERVER.into())));
    let stopped = wait_status(&handle, |s| s.running.is_empty());
    assert_eq!(stopped.configured.len(), 1);

    announce(&handle, &file);
    wait_status(&handle, |s| s.running.len() == 1);
    handle.shutdown();
}

// Why: a server stuck while starting is a reason to restart it, and what was
// asked meanwhile must still get its one answer.
#[test]
fn restart_reaches_a_starting_server_and_keeps_the_question() {
    let tmp = tempfile::tempdir().unwrap();
    let Some((handle, file)) = open_with_server(tmp.path(), "0.4") else {
        return;
    };
    let first = Instant::now();
    wait_status(&handle, |s| !s.starting.is_empty());
    handle.send(SyncCommand::Completion(CompletionRequest {
        id: 1,
        path: file.clone(),
        version: VERSION,
        text: Rope::from_str("fn main() {}\n"),
        byte: 0,
        trigger: None,
    }));
    handle.send(SyncCommand::Restart(None));
    wait_status(&handle, |s| s.starting.is_empty());
    assert!(
        first.elapsed() < Duration::from_millis(400),
        "it had started already"
    );
    assert_eq!(handle.status().running, []);
    let early: Vec<SyncNotice> = std::iter::from_fn(|| handle.try_notice()).collect();
    assert_eq!(early, []);

    announce(&handle, &file);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !matches!(handle.try_notice(), Some(SyncNotice::Completion(_))) {
        assert!(Instant::now() < deadline, "the question got no answer");
        std::thread::sleep(Duration::from_millis(5));
    }
    handle.shutdown();
}
