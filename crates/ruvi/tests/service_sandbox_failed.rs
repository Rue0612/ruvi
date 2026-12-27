//! A service learns whether the program of a sandbox ran at all (decision
//! 0068), and the program can't change that answer.
#![cfg(target_os = "linux")]

#[expect(
    clippy::allow_attributes,
    reason = "the sandbox tests share helpers, and #[expect(dead_code)] is unfulfilled in some"
)]
#[allow(dead_code, reason = "each test binary uses part of the helpers")]
mod service_sandbox_support;

#[path = "../../test-support/needs.rs"]
mod needs;

use std::io::{Read, pipe};
use std::path::Path;

use ruvi_plugin_sdk::services::{Files, WaitError};
use service_sandbox_support::{GRANTED, Service, shell};

#[test]
fn a_program_that_cannot_start_is_a_failure() {
    let Some(service) = Service::new() else {
        return;
    };
    let mut missing = shell("");
    missing.program = "/usr/bin/no-such-program".to_owned();
    let reason = service.failure(missing);
    assert!(reason.contains("no-such-program"), "{reason}");

    // Readable, and not granted to run.
    let mut forbidden = shell("");
    forbidden.program = service.at("project/file").display().to_string();
    forbidden.read.push(service.at("project"));
    let reason = service.failure(forbidden);
    assert!(reason.contains("denied"), "{reason}");
}

#[test]
fn a_sandbox_that_cannot_be_made_is_a_failure() {
    let Some(service) = Service::new() else {
        return;
    };
    // bubblewrap itself fails.
    let mut request = shell("true");
    request.working_dir = "/usr/no-such-folder".into();
    let reason = service.failure(request);
    assert!(reason.contains("no-such-folder"), "{reason}");
}

/// Ruvi's own program in the sandbox ends without a word, or is killed.
#[test]
fn a_trampoline_that_ends_early_is_a_failure() {
    for early in ["/bin/true", "/bin/false"] {
        let Some(service) = Service::with(Path::new(early), GRANTED) else {
            return;
        };
        let reason = service.failure(shell("true"));
        assert!(!reason.is_empty(), "{early}");
    }
}

#[test]
fn a_program_that_ran_is_never_a_failure() {
    let Some(service) = Service::new() else {
        return;
    };
    for code in [0, 1, 125, 126, 127] {
        let script = format!("echo 'ruvi-sandbox: error: no' >&2; exit {code}");
        let ended = service.run(shell(&script));
        assert_eq!((ended.code, ended.err.lines().count()), (code, 1));
    }
}

/// It writes to every open file it can find, its own and of the others in its
/// sandbox, and looks for a way to end them.
#[test]
fn a_program_cannot_say_that_it_never_ran() {
    let Some(service) = Service::new() else {
        return;
    };
    let script = "for f in /proc/[0-9]*/fd/* /proc/self/fd/*; do \
        case $f in /proc/$$/*|/proc/self/*) continue;; esac; \
        (echo 'ruvi-sandbox: error: no' > $f) 2>/dev/null && echo \"wrote $f\"; done; \
        kill -9 1; kill -9 -1; echo end; exit 1";
    let mut request = shell(script);
    request.read.push("/proc/self".into());
    let ended = service.run(request);
    assert_eq!((ended.code, ended.out.as_str()), (1, "end\n"), "{ended:?}");
}

/// The answer to an end that came early is one of the two, never a third.
#[test]
fn a_sandbox_ended_at_once_has_an_answer() {
    let Some(service) = Service::new() else {
        return;
    };
    for _ in 0..20 {
        let (mut out, stdout) = pipe().unwrap();
        let files = Files {
            stdout: Some(stdout.into()),
            ..Files::default()
        };
        let request = shell("echo ran; sleep 1000");
        let mut sandbox = service.start(request, &files).unwrap();
        drop(files);
        sandbox.kill().unwrap();
        let end = sandbox.wait();
        let mut text = String::new();
        out.read_to_string(&mut text).unwrap();
        match end {
            Ok(code) => assert_eq!(code, 128 + 9),
            Err(WaitError::NotStarted(_)) => assert_eq!(text, ""),
            Err(error) => panic!("{error}"),
        }
    }
}
