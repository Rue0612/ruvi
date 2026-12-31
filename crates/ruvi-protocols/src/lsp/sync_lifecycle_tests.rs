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
/// Where the server writes its process id.
const LOG: &str = "server.log";
const VERSION: BufferVersion = BufferVersion(1);

/// Opens a file whose only server takes `delay` seconds to start.
fn open_with_server(dir: &Path, delay: &'static str) -> Option<(SyncHandle, PathBuf)> {
    let python = which_python().ok()?;
    let script = dir.join("server.py");
    std::fs::write(&script, TIMED_SERVER).unwrap();
    let log = dir.join(LOG).display().to_string();
    let setup: Setup = Box::new(move || {
        let args = [delay, "0", &log];
        let definition = python_def(SERVER, &python, &script, "rust", &args);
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

#[cfg(unix)]
/// Kills the only running server, from outside.
fn kill_server(log: &Path) {
    let log = std::fs::read_to_string(log).unwrap();
    let pid = log.lines().rev().find_map(|l| l.strip_prefix("START "));
    let killed = std::process::Command::new("kill")
        .args(["-9", pid.unwrap()])
        .status();
    assert!(killed.unwrap().success());
}

// Why: a crashed server stayed "running", so every file, also one opened
// later, asked a server that was gone, and nothing told the user.
#[cfg(unix)]
#[test]
fn a_server_that_stops_by_itself_is_told_and_can_be_restarted() {
    let tmp = tempfile::tempdir().unwrap();
    let Some((handle, file)) = open_with_server(tmp.path(), "0") else {
        return;
    };
    wait_status(&handle, |s| !s.running.is_empty());
    kill_server(&tmp.path().join(LOG));

    let stopped = wait_status(&handle, |s| !s.failed.is_empty());
    assert_eq!(stopped.running, []);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match handle.try_notice() {
            Some(SyncNotice::Stopped { server }) => {
                assert_eq!(server, SERVER);
                break;
            }
            Some(_) => {}
            None => std::thread::sleep(Duration::from_millis(5)),
        }
        assert!(Instant::now() < deadline, "nobody was told");
    }

    handle.send(SyncCommand::Restart(Some(SERVER.into())));
    announce(&handle, &file);
    let again = wait_status(&handle, |s| !s.running.is_empty());
    assert_eq!((again.running[0].1, again.failed.len()), (1, 0));

    // A stop that was asked for is no crash.
    handle.send(SyncCommand::Restart(None));
    wait_status(&handle, |s| s.running.is_empty());
    std::thread::sleep(Duration::from_millis(100));
    let crash = |n: &SyncNotice| matches!(n, SyncNotice::Stopped { .. });
    assert!(!std::iter::from_fn(|| handle.try_notice()).any(|n| crash(&n)));
    handle.shutdown();
}
