//! The trial, against stand-ins for bubblewrap.

use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::needs::{self, Need};

/// A program that takes bubblewrap's place. Another process writes it: a
/// program that this one has open for writing can't run, and a test that starts
/// something at that moment passes the open file on.
fn stand_in(script: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bwrap");
    let text = dir.path().join("script");
    std::fs::write(&text, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(&text, std::fs::Permissions::from_mode(0o755)).unwrap();
    let copied = Command::new("cp").arg(&text).arg(&path).status().unwrap();
    assert!(copied.success());
    (dir, path)
}

/// Makes the folder after `--dir`; `$real` says how it reads the real root's
/// name.
const MAKES_FOLDERS: &str = r#"
while [ $# -gt 0 ]; do
  if [ "$1" = --dir ]; then dir=$2; fi
  shift
done
[ -n "$dir" ] || exit 0
link=$(readlink "$(dirname "$dir")") || { mkdir -p "$dir"; exit; }
"#;

#[test]
fn one_that_follows_links_is_refused() {
    if !needs::available(&[Need::RunFromTemp]) {
        return;
    }
    let script = format!("{MAKES_FOLDERS} mkdir \"${{link#/oldroot}}/$(basename \"$dir\")\"");
    let (_dir, bwrap) = stand_in(&script);
    assert_eq!(follows_links(&bwrap), Ok(true));
    let problem = ServiceBubblewrap::check(&bwrap).unwrap_err();
    assert_eq!(problem, BubblewrapProblem::FollowsLinks);
    assert!(problem.to_string().contains("0.12"));
}

#[test]
fn one_that_stays_inside_is_fine() {
    if !needs::available(&[Need::RunFromTemp]) {
        return;
    }
    let (_dir, bwrap) = stand_in(&format!("{MAKES_FOLDERS} exit 1"));
    assert_eq!(ServiceBubblewrap::check(&bwrap).unwrap().path(), bwrap);
}

#[test]
fn one_that_does_not_work_is_never_called_fine() {
    if !needs::available(&[Need::RunFromTemp]) {
        return;
    }
    for script in ["echo no >&2; exit 1", "exit 0"] {
        let (_dir, bwrap) = stand_in(script);
        let problem = ServiceBubblewrap::check(&bwrap).unwrap_err();
        assert!(matches!(problem, BubblewrapProblem::Fails(_)), "{script}");
    }
    let missing = ServiceBubblewrap::check(Path::new("/nonexistent/bwrap"));
    assert!(matches!(missing, Err(BubblewrapProblem::Fails(_))));
    // Without the option that mounts an open folder.
    let script = format!("case \"$*\" in *--ro-bind-fd*) exit 1;; esac\n{MAKES_FOLDERS} exit 1");
    let (_dir, bwrap) = stand_in(&script);
    assert!(matches!(
        ServiceBubblewrap::check(&bwrap),
        Err(BubblewrapProblem::Fails(_))
    ));
}
