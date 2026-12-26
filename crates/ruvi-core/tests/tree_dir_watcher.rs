//! Regression tests for non-recursive file-tree directory watching in [`FileWatcher`].

use std::fs;
use std::thread;
use std::time::{Duration, Instant};

use ruvi_core::watcher::{FileWatcher, WatchEvent, normalize_watch_path};
use tempfile::tempdir;

fn wait_for_events<F>(
    watcher: &mut FileWatcher,
    timeout: Duration,
    mut predicate: F,
) -> Vec<WatchEvent>
where
    F: FnMut(&[WatchEvent]) -> bool,
{
    let deadline = Instant::now() + timeout;
    let mut collected = Vec::new();
    while Instant::now() < deadline {
        let mut ready = watcher.poll_events(Instant::now());
        collected.append(&mut ready);
        if predicate(&collected) {
            return collected;
        }
        thread::sleep(Duration::from_millis(20));
    }
    collected
}

#[test]
fn sync_tree_dirs_reports_external_create_rename_remove_and_releases_on_unwatch() {
    let dir = tempdir().unwrap();
    let sub = dir.path().join("sub");
    fs::create_dir(&sub).unwrap();
    let existing = dir.path().join("existing.rs");
    fs::write(&existing, "fn main() {}\n").unwrap();

    let mut watcher = FileWatcher::new(Duration::from_millis(50), None).unwrap();
    watcher.sync_tree_dirs(&[dir.path().to_path_buf(), sub.clone()]);
    assert_eq!(watcher.active_dir_watch_count(), 2);

    let norm_root = normalize_watch_path(dir.path());
    let norm_sub = normalize_watch_path(&sub);

    // Modifying an existing file's contents should not trigger a directory-listing rescan.
    fs::write(&existing, "fn main() { println!(\"hi\"); }\n").unwrap();
    thread::sleep(Duration::from_millis(160));
    assert!(
        !watcher
            .poll_events(Instant::now())
            .contains(&WatchEvent::TreeDirChanged(norm_root.clone())),
        "content-only writes should not emit TreeDirChanged"
    );

    // Creating a new file externally emits TreeDirChanged for its parent directory.
    let created = dir.path().join("external_new.rs");
    fs::write(&created, "// new\n").unwrap();
    let create_events = wait_for_events(&mut watcher, Duration::from_secs(3), |evs| {
        evs.contains(&WatchEvent::TreeDirChanged(norm_root.clone()))
    });
    assert!(create_events.contains(&WatchEvent::TreeDirChanged(norm_root.clone())));

    // Creating and removing a file inside an expanded subdirectory emits TreeDirChanged for sub.
    let sub_file = sub.join("nested.rs");
    fs::write(&sub_file, "// nested\n").unwrap();
    let sub_events = wait_for_events(&mut watcher, Duration::from_secs(3), |evs| {
        evs.contains(&WatchEvent::TreeDirChanged(norm_sub.clone()))
    });
    assert!(sub_events.contains(&WatchEvent::TreeDirChanged(norm_sub.clone())));

    // Renaming a file externally emits TreeDirChanged.
    let renamed = dir.path().join("external_renamed.rs");
    fs::rename(&created, &renamed).unwrap();
    let rename_events = wait_for_events(&mut watcher, Duration::from_secs(3), |evs| {
        evs.contains(&WatchEvent::TreeDirChanged(norm_root.clone()))
    });
    assert!(rename_events.contains(&WatchEvent::TreeDirChanged(norm_root.clone())));

    // Removing a file externally emits TreeDirChanged.
    fs::remove_file(&renamed).unwrap();
    let remove_events = wait_for_events(&mut watcher, Duration::from_secs(3), |evs| {
        evs.contains(&WatchEvent::TreeDirChanged(norm_root.clone()))
    });
    assert!(remove_events.contains(&WatchEvent::TreeDirChanged(norm_root)));

    // Syncing to empty releases all tree directory watches.
    watcher.sync_tree_dirs(&[]);
    assert_eq!(watcher.active_dir_watch_count(), 0);
}
