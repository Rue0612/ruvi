use std::os::unix::fs::{PermissionsExt as _, symlink};

use super::*;

fn paths(home: &Path) -> XdgPaths {
    XdgPaths::from_dirs(home.join("config"), home.join("data"), home.join("state"))
}

fn runtime(home: &Path) -> OsString {
    let dir = home.join("run");
    ruvi_core::persistence::create_private_dir(&dir).unwrap();
    dir.into_os_string()
}

#[test]
fn each_data_directory_has_its_own_process() {
    let tmp = tempfile::tempdir().unwrap();
    let runtime = runtime(tmp.path());
    let find = |home: &str| Place::find(&paths(&tmp.path().join(home)), Some(runtime.clone()));
    let one = find("one").unwrap();
    assert_eq!(one.socket, find("one").unwrap().socket);
    assert_ne!(one.socket, find("two").unwrap().socket);
    assert!(one.socket.starts_with(tmp.path().join("run/ruvi")));
}

/// Why: a runtime directory can be another user's, after `su`, or missing.
#[test]
fn a_runtime_directory_that_is_not_private_is_not_used() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = paths(tmp.path());
    let dir = runtime(tmp.path());
    let first = |runtime: &OsString| socket_dirs(&paths, Some(runtime.clone())).swap_remove(0);
    let own = Path::new(&dir).join("ruvi");
    assert_eq!(first(&dir), own);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).unwrap();
    assert_ne!(first(&dir), own);
    assert_ne!(first(&"run".into()), Path::new("run/ruvi"));
    let last = socket_dirs(&paths, None).pop().unwrap();
    assert_eq!(last, paths.state_dir);
}

#[test]
fn one_holds_the_lock_and_nobody_can_read_it() {
    let tmp = tempfile::tempdir().unwrap();
    let place = Place::find(&paths(tmp.path()), Some(runtime(tmp.path()))).unwrap();
    let held = place.lock().unwrap();
    assert!(held.is_some());
    assert!(place.lock().unwrap().is_none());
    drop(held);
    assert!(place.lock().unwrap().is_some());
    let mode = place.lock.metadata().unwrap().permissions().mode();
    assert_eq!(mode & 0o777, LOCK_MODE);
}

/// Why: a program that another thread is starting holds a copy of the file for
/// an instant, and a service that starts then would find the lock taken.
#[test]
fn the_lock_is_free_at_once_while_a_copy_is_held() {
    let tmp = tempfile::tempdir().unwrap();
    let place = Place::find(&paths(tmp.path()), Some(runtime(tmp.path()))).unwrap();
    let held = place.lock().unwrap().unwrap();
    let copy = held.0.try_clone().unwrap();
    drop(held);
    assert!(place.lock().unwrap().is_some());
    drop(copy);
}

#[test]
fn a_folder_holds_what_is_in_it_and_behind_its_links() {
    let tmp = tempfile::tempdir().unwrap();
    let real = tmp.path().join("real");
    std::fs::create_dir_all(real.join("run")).unwrap();
    symlink(&real, tmp.path().join("link")).unwrap();
    // Not made yet.
    let dir = tmp.path().join("link/run/ruvi");
    assert!(holds(&real, &dir));
    assert!(holds(tmp.path(), &dir));
    assert!(holds(&tmp.path().join("link"), &dir));
    assert!(!holds(&real.join("run/other"), &dir));
    std::fs::create_dir(&dir).unwrap();
    assert!(holds(&real.join("run/ruvi"), &dir));
}
