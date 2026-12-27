//! `ruvi --service-exec`, which turns itself into a plugin's service.
#![cfg(unix)]

use std::io::{BufRead as _, BufReader};
use std::os::unix::fs::PermissionsExt as _;
use std::process::{Command, Stdio};

use rustix::process::{Pid, getsid};

const RUVI: &str = env!("CARGO_BIN_EXE_ruvi");
const FLAG: &str = "--service-exec";
/// Exit status when the program cannot run.
const FAILURE: i32 = 125;

/// Why: a service in the terminal's session ends with the terminal.
#[test]
fn the_program_leaves_the_session_and_keeps_the_process() {
    let mut child = Command::new(RUVI)
        .args([FLAG, "/bin/sh", "-c", "echo \"$1\"; read -r end", "sh"])
        .arg("--help")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    let mut said = BufReader::new(child.stdout.take().unwrap());
    said.read_line(&mut line).unwrap();
    // The arguments are the program's, also those Ruvi knows.
    assert_eq!(line, "--help\n");

    let pid = Pid::from_raw(i32::try_from(child.id()).unwrap());
    let session = getsid(pid).unwrap();
    assert_eq!(Some(session), pid);
    assert_ne!(session, getsid(None).unwrap());
    drop(child.stdin.take());
    child.wait().unwrap();
}

#[test]
fn a_program_that_cannot_run_is_named() {
    let output = Command::new(RUVI)
        .args([FLAG, "/no/such/program"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(FAILURE));
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.starts_with("cannot run /no/such/program: "), "{said}");
}

/// Why: `ruvi *` in a hostile project, with files called `--service-exec`,
/// `sh` and `x.sh`, must not run `x.sh`.
#[test]
fn file_names_never_run_a_program() {
    let project = tempfile::tempdir().unwrap();
    let ran = project.path().join("ran");
    let script = format!("#!/bin/sh\n: > '{}'\n", ran.display());
    let path = project.path().join("x.sh");
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    for files in [&["sh", "x.sh"][..], &["./x.sh"]] {
        let output = Command::new(RUVI)
            .arg(FLAG)
            .args(files)
            .current_dir(project.path())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(FAILURE), "{files:?}");
        assert!(!ran.exists(), "{files:?}");
    }
}
