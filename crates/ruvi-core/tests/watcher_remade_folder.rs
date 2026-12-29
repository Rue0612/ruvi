//! A watched folder that is removed or moved away, and made again, stays watched.
#![cfg(target_os = "linux")]

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use ruvi_core::watcher::{FileWatcher, WatchEvent, normalize_watch_path};

const PAUSE: Duration = Duration::from_millis(20);
const DEADLINE: Duration = Duration::from_secs(5);

/// A folder with `sub/a.txt` and `sub/b.txt`, by their watched names.
fn project() -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let sub = normalize_watch_path(temp.path()).join("sub");
    fs::create_dir(&sub).unwrap();
    let (a, b) = (sub.join("a.txt"), sub.join("b.txt"));
    fs::write(&a, "a\n").unwrap();
    fs::write(&b, "b\n").unwrap();
    (temp, sub, a, b)
}

fn watching(files: &[&Path]) -> FileWatcher {
    let mut watcher = FileWatcher::new(PAUSE, None).unwrap();
    for file in files {
        watcher.watch_buffer_file(file).unwrap();
    }
    watcher
}

/// Polls until `wanted` shows up.
fn expect(watcher: &mut FileWatcher, wanted: &WatchEvent) {
    let deadline = Instant::now() + DEADLINE;
    let mut seen = Vec::new();
    while !seen.contains(wanted) {
        assert!(Instant::now() < deadline, "no {wanted:?}, only {seen:?}");
        thread::sleep(PAUSE);
        seen.extend(watcher.poll_events(Instant::now()));
    }
}

/// Lets every pending notification arrive and returns what they said.
fn settle(watcher: &mut FileWatcher) -> Vec<WatchEvent> {
    let mut seen = Vec::new();
    for _ in 0..10 {
        thread::sleep(PAUSE);
        seen.extend(watcher.poll_events(Instant::now()));
    }
    seen
}

fn changed(path: &Path) -> WatchEvent {
    WatchEvent::BufferFileChanged(path.to_path_buf())
}

fn removed(path: &Path) -> WatchEvent {
    WatchEvent::BufferFileRemoved(path.to_path_buf())
}

/// A later write is noticed, so the folder itself is watched again.
fn assert_noticed(watcher: &mut FileWatcher, file: &Path) {
    settle(watcher);
    fs::write(file, "later\n").unwrap();
    expect(watcher, &changed(file));
}

#[test]
fn a_removed_folder_made_again_stays_watched() {
    let (_temp, sub, a, b) = project();
    let mut watcher = watching(&[&a, &b]);
    fs::remove_dir_all(&sub).unwrap();
    expect(&mut watcher, &removed(&a));
    fs::create_dir(&sub).unwrap();
    fs::write(&a, "again\n").unwrap();
    expect(&mut watcher, &changed(&a));
    assert_noticed(&mut watcher, &a);
}

#[test]
fn a_folder_made_again_before_the_next_poll_stays_watched() {
    let (_temp, sub, a, _) = project();
    let mut watcher = watching(&[&a]);
    fs::remove_dir_all(&sub).unwrap();
    fs::create_dir(&sub).unwrap();
    fs::write(&a, "again\n").unwrap();
    expect(&mut watcher, &changed(&a));
    assert_noticed(&mut watcher, &a);
}

#[test]
fn a_folder_moved_away_is_not_followed() {
    let (temp, sub, a, _) = project();
    let mut watcher = watching(&[&a]);
    fs::rename(&sub, temp.path().join("old")).unwrap();
    expect(&mut watcher, &removed(&a));
    fs::create_dir(&sub).unwrap();
    fs::write(&a, "again\n").unwrap();
    expect(&mut watcher, &changed(&a));
    assert_noticed(&mut watcher, &a);
}

#[test]
fn folders_made_again_one_level_at_a_time_stay_watched() {
    let (_temp, sub, _, _) = project();
    let deep = sub.join("deep");
    fs::create_dir(&deep).unwrap();
    let file = deep.join("c.txt");
    fs::write(&file, "c\n").unwrap();
    let mut watcher = watching(&[&file]);
    fs::remove_dir_all(&sub).unwrap();
    expect(&mut watcher, &removed(&file));
    settle(&mut watcher);
    fs::create_dir(&sub).unwrap();
    // A level that is back says nothing again about the file still missing.
    assert_eq!(settle(&mut watcher), []);
    fs::create_dir(&deep).unwrap();
    assert_eq!(settle(&mut watcher), []);
    fs::write(&file, "again\n").unwrap();
    expect(&mut watcher, &changed(&file));
}

#[test]
fn a_file_opened_before_its_folder_exists_is_watched_once_it_does() {
    let (_temp, sub, _, _) = project();
    let new = sub.join("new");
    let file = new.join("d.txt");
    let mut watcher = watching(&[&file]);
    fs::create_dir(&new).unwrap();
    settle(&mut watcher);
    fs::write(&file, "d\n").unwrap();
    expect(&mut watcher, &changed(&file));
}

#[test]
fn folders_that_lead_to_a_new_file_say_nothing_about_it() {
    let (_temp, sub, _, _) = project();
    let new = sub.join("new");
    let mut watcher = watching(&[&new.join("deep").join("e.txt")]);
    fs::create_dir(&new).unwrap();
    assert_eq!(settle(&mut watcher), []);
}

#[test]
fn a_folder_and_its_watched_parent() {
    let (temp, sub, a, _) = project();
    let outer = normalize_watch_path(temp.path()).join("o.txt");
    fs::write(&outer, "o\n").unwrap();
    let mut watcher = watching(&[&outer, &a]);
    fs::remove_dir_all(&sub).unwrap();
    expect(&mut watcher, &removed(&a));
    assert_noticed(&mut watcher, &outer);
    fs::create_dir(&sub).unwrap();
    fs::write(&a, "again\n").unwrap();
    expect(&mut watcher, &changed(&a));
    assert_noticed(&mut watcher, &a);
    assert_noticed(&mut watcher, &outer);
    assert_eq!(watcher.active_dir_watch_count(), 2);
}

#[test]
fn git_and_themes_folders_made_again_stay_watched() {
    let (_temp, sub, _, _) = project();
    let (git, themes) = (sub.join(".git"), sub.join("themes"));
    fs::create_dir(&git).unwrap();
    fs::create_dir(&themes).unwrap();
    let mut watcher = FileWatcher::new(PAUSE, None).unwrap();
    watcher.watch_git_dir(&git).unwrap();
    watcher.watch_themes_dir(&themes).unwrap();
    fs::remove_dir_all(&sub).unwrap();
    settle(&mut watcher);
    fs::create_dir_all(&git).unwrap();
    fs::create_dir(&themes).unwrap();
    settle(&mut watcher);
    let (head, theme) = (git.join("HEAD"), themes.join("t.toml"));
    fs::write(&head, "ref: refs/heads/x\n").unwrap();
    expect(&mut watcher, &WatchEvent::GitStateChanged(head));
    fs::write(&theme, "\n").unwrap();
    expect(&mut watcher, &WatchEvent::ThemeChanged(theme));
}

#[test]
fn closing_the_files_of_a_missing_folder_leaves_no_watch() {
    let (_temp, sub, a, b) = project();
    let mut watcher = watching(&[&a, &b]);
    fs::remove_dir_all(&sub).unwrap();
    expect(&mut watcher, &removed(&a));
    watcher.unwatch_buffer_file(&a).unwrap();
    watcher.unwatch_buffer_file(&b).unwrap();
    assert_eq!(watcher.active_dir_watch_count(), 0);
}
