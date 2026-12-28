//! What the watcher says when a link takes the place of an open file.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::symlink;
use std::time::{Duration, Instant};

use ruvi_core::watcher::{FileWatcher, WatchEvent};
use tempfile::tempdir;

#[test]
fn a_link_in_place_of_a_watched_file_is_its_change() {
    const TIMEOUT: Duration = Duration::from_secs(5);
    const PAUSE: Duration = Duration::from_millis(20);
    let dir = tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let (file, other) = (base.join("a.txt"), base.join("other.txt"));
    fs::write(&file, "a").unwrap();
    fs::write(&other, "b").unwrap();
    let mut watcher = FileWatcher::new(PAUSE, None).unwrap();
    watcher.watch_buffer_file(&file).unwrap();
    symlink(&other, base.join("new")).unwrap();
    fs::rename(base.join("new"), &file).unwrap();
    let changed = WatchEvent::BufferFileChanged(file);
    let start = Instant::now();
    while !watcher.poll_events(Instant::now()).contains(&changed) {
        assert!(start.elapsed() < TIMEOUT, "no event");
        std::thread::sleep(PAUSE);
    }
}
