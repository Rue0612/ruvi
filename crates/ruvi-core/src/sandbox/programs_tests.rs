//! Tests of where the programs of the system are looked up.

use std::os::unix::fs::PermissionsExt;

use super::*;

const SCRIPT: &str = "#!/bin/sh\necho the project\n";

fn project_with(program: &str) -> tempfile::TempDir {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join(program);
    std::fs::write(&path, SCRIPT).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    project
}

/// An empty part of `$PATH` is the current folder too.
#[test]
fn a_program_of_the_project_is_not_one_of_the_system() {
    let project = project_with("ruvi-test-tool");
    for path in ["", ":/usr/bin:/bin", ".:/usr/bin", "/usr/bin::/bin", "./"] {
        let mut command = command_in("ruvi-test-tool", Some(OsStr::new(path)));
        let ran = command.current_dir(&project).output();
        assert!(ran.is_err(), "{path:?} ran it");
    }
}

/// What the program starts by name is looked up in the same folders.
#[test]
fn a_program_starts_none_of_the_project_either() {
    let project = project_with("true");
    let mut command = command_in("sh", Some(OsStr::new(":.:/usr/bin:/bin")));
    let command = command.args(["-c", "env true"]).current_dir(&project);
    let said = command.output().unwrap();
    assert!(said.status.success() && said.stdout.is_empty(), "{said:?}");
}

#[test]
fn the_folders_with_a_full_path_keep_their_order() {
    let full = |path: &str| full_paths(Some(OsStr::new(path)));
    assert_eq!(full("/b:bin:/a::./c:/d"), "/b:/a:/d");
    assert_eq!(full("bin"), DEFAULT_PATH);
    assert_eq!(full_paths(None), DEFAULT_PATH);
}
