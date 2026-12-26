#![forbid(unsafe_code)]
//! Regression tests and filter latency benchmark for [`FileTree`] directory caching.

use std::fs;
use std::path::PathBuf;
use std::time::Instant;

#[expect(dead_code, reason = "test includes binary module via #[path]")]
#[path = "../src/features/file_tree.rs"]
mod file_tree;
#[expect(dead_code, reason = "test includes binary module via #[path]")]
#[path = "../src/plugin.rs"]
mod plugin;

use file_tree::FileTree;
use ruvi_core::editor::FloatId;
use ruvi_modal::{CommandId, KeyCode, KeyModifiers, KeyPress, ModalEngine};
use tempfile::tempdir;

fn select_name(tree: &mut FileTree, registry: &ruvi_modal::KeymapRegistry, name: &str) {
    let count = tree.visible_paths().len();
    let _ = tree.handle_command(&CommandId::new("file_tree.top"));
    for _ in 0..count {
        if tree
            .selected_path()
            .and_then(|p| p.file_name())
            .is_some_and(|n| n == name)
        {
            return;
        }
        let _ = tree.handle_popup_key(KeyPress::char('j'), registry);
    }
    panic!(
        "entry {name:?} not found in visible tree: {:?}",
        tree.visible_paths()
    );
}

fn type_filter(tree: &mut FileTree, text: &str) {
    for ch in text.chars() {
        let _ = tree.handle_prompt_key(KeyPress::char(ch));
    }
}

#[test]
fn filter_keystrokes_perform_zero_disk_scans_and_preserve_order_and_selection() {
    let dir = tempdir().unwrap();
    fs::create_dir(dir.path().join("zeta")).unwrap();
    fs::create_dir(dir.path().join("Alpha")).unwrap();
    fs::write(dir.path().join("Alpha/NestedTarget.rs"), "").unwrap();
    fs::write(dir.path().join("Alpha/other.rs"), "").unwrap();
    fs::write(dir.path().join("apple.rs"), "").unwrap();
    fs::write(dir.path().join("Beta.rs"), "").unwrap();
    fs::write(dir.path().join("beta.rs"), "").unwrap();

    let mut modal = ModalEngine::new();
    let float_id = FloatId(1);
    FileTree::register_keymaps(modal.registry_mut(), float_id);

    let mut tree = FileTree::new(dir.path().to_path_buf(), float_id, false);
    tree.open(None);

    // Directories first, case-insensitive alphabetical, exact-case tie-break (`Beta.rs` < `beta.rs`).
    let root_names: Vec<String> = tree
        .visible_paths()
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        root_names,
        vec!["Alpha", "zeta", "apple.rs", "Beta.rs", "beta.rs"]
    );

    // Expand `Alpha` (only `Alpha` should be scanned).
    tree.reset_dir_scan_count();
    select_name(&mut tree, modal.registry(), "Alpha");
    let _ = tree.handle_popup_key(KeyPress::char('l'), modal.registry());
    assert_eq!(tree.dir_scan_count(), 1);
    assert!(
        tree.visible_paths()
            .contains(&dir.path().join("Alpha/NestedTarget.rs"))
    );

    // `/` filter keystrokes: typing, backspace, Enter, and Esc must perform zero disk scans.
    tree.reset_dir_scan_count();
    let _ = tree.handle_popup_key(KeyPress::char('/'), modal.registry());
    type_filter(&mut tree, "nestedt");
    assert_eq!(tree.dir_scan_count(), 0);
    // Ancestor `Alpha` is kept for the nested child match, and `direct_match` selects the child.
    assert_eq!(
        tree.visible_paths(),
        vec![
            dir.path().join("Alpha"),
            dir.path().join("Alpha/NestedTarget.rs"),
        ]
    );
    assert_eq!(
        tree.selected_path(),
        Some(dir.path().join("Alpha/NestedTarget.rs").as_path())
    );

    // Backspace + Enter + reopen `/` + Esc: still zero disk scans.
    let _ = tree.handle_prompt_key(KeyPress::new(KeyCode::Backspace, KeyModifiers::NONE));
    let _ = tree.handle_prompt_key(KeyPress::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(tree.filter_query(), "nested");
    assert_eq!(tree.dir_scan_count(), 0);

    let _ = tree.handle_popup_key(KeyPress::char('/'), modal.registry());
    let _ = tree.handle_prompt_key(KeyPress::new(KeyCode::Esc, KeyModifiers::NONE));
    assert_eq!(tree.filter_query(), "");
    assert_eq!(tree.dir_scan_count(), 0);
    assert_eq!(tree.visible_paths().len(), 7);
}

#[cfg(unix)]
#[test]
fn symlink_directory_detection_and_cycle_prevention_in_memory() {
    use std::os::unix::fs::symlink;

    let dir = tempdir().unwrap();
    let target = tempdir().unwrap();
    fs::write(target.path().join("inside_link.rs"), "").unwrap();
    fs::write(dir.path().join("plain.rs"), "").unwrap();
    symlink(target.path(), dir.path().join("link_dir")).unwrap();
    symlink(dir.path(), dir.path().join("loop_root")).unwrap();

    let mut modal = ModalEngine::new();
    let float_id = FloatId(2);
    FileTree::register_keymaps(modal.registry_mut(), float_id);

    let mut tree = FileTree::new(dir.path().to_path_buf(), float_id, false);
    tree.open(None);

    // Both symlinked directories sort before regular files.
    let names: Vec<String> = tree
        .visible_paths()
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["link_dir", "loop_root", "plain.rs"]);

    // Expanding `link_dir` reveals its children; expanding `loop_root` does not recurse infinitely.
    select_name(&mut tree, modal.registry(), "link_dir");
    let _ = tree.handle_popup_key(KeyPress::char('l'), modal.registry());
    select_name(&mut tree, modal.registry(), "loop_root");
    let _ = tree.handle_popup_key(KeyPress::char('l'), modal.registry());
    assert!(
        tree.visible_paths()
            .contains(&dir.path().join("link_dir/inside_link.rs"))
    );

    // In-memory filtering preserves symlink cycle prevention with zero disk scans.
    tree.reset_dir_scan_count();
    let _ = tree.handle_popup_key(KeyPress::char('/'), modal.registry());
    type_filter(&mut tree, "inside_link");
    assert_eq!(tree.dir_scan_count(), 0);
    assert_eq!(
        tree.visible_paths(),
        vec![
            dir.path().join("link_dir"),
            dir.path().join("link_dir/inside_link.rs"),
        ]
    );
    assert_eq!(
        tree.selected_path(),
        Some(dir.path().join("link_dir/inside_link.rs").as_path())
    );
}

#[test]
fn disk_changes_reflected_on_refresh_expand_collapse_and_invalidation() {
    let dir = tempdir().unwrap();
    fs::create_dir(dir.path().join("sub")).unwrap();
    fs::write(dir.path().join("sub/initial.rs"), "").unwrap();

    let mut modal = ModalEngine::new();
    let float_id = FloatId(3);
    FileTree::register_keymaps(modal.registry_mut(), float_id);

    let mut tree = FileTree::new(dir.path().to_path_buf(), float_id, false);
    tree.open(None);
    select_name(&mut tree, modal.registry(), "sub");
    let _ = tree.handle_popup_key(KeyPress::char('l'), modal.registry());
    assert!(
        tree.visible_paths()
            .contains(&dir.path().join("sub/initial.rs"))
    );

    // 1. Collapse and re-expand `sub` picks up disk changes by rescanning only `sub`.
    let added = dir.path().join("sub/after_reexpand.rs");
    fs::write(&added, "").unwrap();
    tree.reset_dir_scan_count();
    select_name(&mut tree, modal.registry(), "sub");
    let _ = tree.handle_popup_key(KeyPress::char('h'), modal.registry());
    assert_eq!(tree.dir_scan_count(), 0);
    let _ = tree.handle_popup_key(KeyPress::char('l'), modal.registry());
    assert_eq!(tree.dir_scan_count(), 1);
    assert!(tree.visible_paths().contains(&added));

    // 2. Explicit `file_tree.refresh` (`R`) picks up new root files.
    let root_added = dir.path().join("root_added.rs");
    fs::write(&root_added, "").unwrap();
    let _ = tree.handle_popup_key(KeyPress::char('R'), modal.registry());
    assert!(tree.visible_paths().contains(&root_added));

    // 3. `invalidate_path` drops only the affected parent directory and refreshes when open.
    let watched = dir.path().join("sub/watched.rs");
    fs::write(&watched, "").unwrap();
    tree.reset_dir_scan_count();
    assert!(tree.invalidate_path(&watched));
    assert_eq!(tree.dir_scan_count(), 1);
    assert!(tree.visible_paths().contains(&watched));

    // 4. `invalidate_all` rescans everything when open.
    let git_changed = dir.path().join("sub/git_changed.rs");
    fs::write(&git_changed, "").unwrap();
    tree.reset_dir_scan_count();
    assert!(tree.invalidate_all());
    assert_eq!(tree.dir_scan_count(), 2);
    assert!(tree.visible_paths().contains(&git_changed));

    // 5. Invalidation while closed performs zero disk scans and returns `false`.
    tree.close();
    tree.reset_dir_scan_count();
    assert!(!tree.invalidate_path(&watched));
    assert!(!tree.invalidate_all());
    assert_eq!(tree.dir_scan_count(), 0);
}

#[test]
fn switching_root_clears_cached_entries() {
    let root_a = tempdir().unwrap();
    let root_b = tempdir().unwrap();
    fs::create_dir(root_a.path().join("dir_a")).unwrap();
    fs::write(root_a.path().join("dir_a/only_in_a.rs"), "").unwrap();
    fs::write(root_b.path().join("only_in_b.rs"), "").unwrap();

    let mut modal = ModalEngine::new();
    let float_id = FloatId(4);
    FileTree::register_keymaps(modal.registry_mut(), float_id);

    let mut tree = FileTree::new(root_a.path().to_path_buf(), float_id, false);
    tree.open(None);
    select_name(&mut tree, modal.registry(), "dir_a");
    let _ = tree.handle_popup_key(KeyPress::char('l'), modal.registry());
    assert!(
        tree.visible_paths()
            .contains(&root_a.path().join("dir_a/only_in_a.rs"))
    );

    tree.open(Some(root_b.path().to_path_buf()));
    assert_eq!(
        tree.visible_paths(),
        vec![root_b.path().join("only_in_b.rs")]
    );

    tree.reset_dir_scan_count();
    let _ = tree.handle_popup_key(KeyPress::char('/'), modal.registry());
    type_filter(&mut tree, "only_in");
    assert_eq!(tree.dir_scan_count(), 0);
    assert_eq!(
        tree.visible_paths(),
        vec![root_b.path().join("only_in_b.rs")]
    );
}

#[test]
fn benchmark_cached_filter_keystrokes_vs_uncached_disk_refresh() {
    let dir = tempdir().unwrap();
    let mut subdirs: Vec<PathBuf> = Vec::new();
    for d in 0..10 {
        let sub = dir.path().join(format!("module_{d:02}"));
        fs::create_dir(&sub).unwrap();
        for f in 0..50 {
            fs::write(sub.join(format!("Component_{d:02}_{f:02}.rs")), "").unwrap();
        }
        subdirs.push(sub);
    }

    let mut modal = ModalEngine::new();
    let float_id = FloatId(5);
    FileTree::register_keymaps(modal.registry_mut(), float_id);

    let mut tree = FileTree::new(dir.path().to_path_buf(), float_id, false);
    tree.open(None);
    for sub in &subdirs {
        let name = sub.file_name().unwrap().to_string_lossy().into_owned();
        select_name(&mut tree, modal.registry(), &name);
        let _ = tree.handle_popup_key(KeyPress::char('l'), modal.registry());
    }
    assert_eq!(tree.visible_paths().len(), 510);

    let keys = [
        KeyPress::char('c'),
        KeyPress::char('o'),
        KeyPress::char('m'),
        KeyPress::char('p'),
        KeyPress::char('o'),
        KeyPress::char('n'),
        KeyPress::char('e'),
        KeyPress::char('n'),
        KeyPress::char('t'),
        KeyPress::char('_'),
        KeyPress::char('0'),
        KeyPress::char('7'),
        KeyPress::new(KeyCode::Backspace, KeyModifiers::NONE),
        KeyPress::char('9'),
        KeyPress::new(KeyCode::Enter, KeyModifiers::NONE),
    ];

    // Baseline: full disk refresh per keystroke (pre-cache behavior).
    let uncached_start = Instant::now();
    for _ in &keys {
        let _ = tree.handle_command(&CommandId::new("file_tree.refresh"));
    }
    let uncached_elapsed = uncached_start.elapsed();

    // Cached: incremental `/` filter keystrokes in memory.
    tree.reset_dir_scan_count();
    let _ = tree.handle_popup_key(KeyPress::char('/'), modal.registry());
    let cached_start = Instant::now();
    for key in keys {
        let _ = tree.handle_prompt_key(key);
    }
    let cached_elapsed = cached_start.elapsed();

    assert_eq!(tree.dir_scan_count(), 0);
    assert_eq!(tree.visible_paths().len(), 51);
    eprintln!(
        "FileTree filter benchmark (510 entries, {} keys): uncached_disk={:?}, cached_mem={:?}",
        keys.len(),
        uncached_elapsed,
        cached_elapsed
    );
    assert!(
        cached_elapsed < uncached_elapsed,
        "expected cached in-memory filtering ({cached_elapsed:?}) to be faster than uncached disk refresh ({uncached_elapsed:?})"
    );
}

#[test]
fn watched_dirs_track_open_expand_collapse_close_and_stay_clean_during_filter() {
    let dir = tempdir().unwrap();
    let sub = dir.path().join("src");
    fs::create_dir(&sub).unwrap();
    fs::write(sub.join("lib.rs"), "").unwrap();

    let mut modal = ModalEngine::new();
    FileTree::register_keymaps(modal.registry_mut(), FloatId(1));
    let mut tree = FileTree::new(dir.path().to_path_buf(), FloatId(1), false);
    assert!(tree.take_watched_dirs_if_changed().is_none());

    tree.open(None);
    let opened = tree.take_watched_dirs_if_changed().unwrap();
    assert_eq!(opened, vec![dir.path().to_path_buf()]);
    assert!(tree.take_watched_dirs_if_changed().is_none());

    // Expand `src/` -> watched dirs now include both root and `src/`.
    select_name(&mut tree, modal.registry(), "src");
    let _ = tree.handle_popup_key(KeyPress::char('l'), modal.registry());
    let mut expanded = tree.take_watched_dirs_if_changed().unwrap();
    expanded.sort();
    let mut expected = vec![dir.path().to_path_buf(), sub.clone()];
    expected.sort();
    assert_eq!(expanded, expected);

    // Filtering via `/` must not mark watches dirty or trigger disk scans.
    let _ = tree.handle_popup_key(KeyPress::char('/'), modal.registry());
    let _ = tree.handle_prompt_key(KeyPress::char('l'));
    let _ = tree.handle_prompt_key(KeyPress::char('i'));
    let _ = tree.handle_prompt_key(KeyPress::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(tree.take_watched_dirs_if_changed().is_none());

    // Collapsing `src/` drops it from watched dirs; closing drops all watched dirs.
    let _ = tree.handle_command(&CommandId::new("file_tree.dismiss"));
    select_name(&mut tree, modal.registry(), "src");
    let _ = tree.handle_popup_key(KeyPress::char('h'), modal.registry());
    assert_eq!(
        tree.take_watched_dirs_if_changed().unwrap(),
        vec![dir.path().to_path_buf()]
    );

    tree.close();
    assert_eq!(
        tree.take_watched_dirs_if_changed().unwrap(),
        Vec::<std::path::PathBuf>::new()
    );
    assert!(tree.take_watched_dirs_if_changed().is_none());
}

#[test]
fn external_changes_update_cached_tree_via_file_watcher_without_manual_refresh() {
    use ruvi_core::watcher::{FileWatcher, WatchEvent};
    use std::thread;
    use std::time::Duration;

    let dir = tempdir().unwrap();
    let sub_a = dir.path().join("alpha");
    let sub_b = dir.path().join("beta");
    fs::create_dir(&sub_a).unwrap();
    fs::create_dir(&sub_b).unwrap();
    fs::write(sub_a.join("a.rs"), "").unwrap();
    fs::write(sub_b.join("b.rs"), "").unwrap();

    let mut modal = ModalEngine::new();
    FileTree::register_keymaps(modal.registry_mut(), FloatId(1));
    let mut tree = FileTree::new(dir.path().to_path_buf(), FloatId(1), false);
    tree.open(None);
    // Expand both `alpha` and `beta`.
    select_name(&mut tree, modal.registry(), "alpha");
    let _ = tree.handle_popup_key(KeyPress::char('l'), modal.registry());
    select_name(&mut tree, modal.registry(), "beta");
    let _ = tree.handle_popup_key(KeyPress::char('l'), modal.registry());

    let mut watcher = FileWatcher::new(Duration::from_millis(50), None).unwrap();
    if let Some(dirs) = tree.take_watched_dirs_if_changed() {
        watcher.sync_tree_dirs(&dirs);
    }
    assert_eq!(watcher.active_dir_watch_count(), 3);

    // Create a file externally inside `alpha/` without pressing `R`.
    let ext_file = sub_a.join("created_outside.rs");
    fs::write(&ext_file, "// outside\n").unwrap();

    tree.reset_dir_scan_count();
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut updated = false;
    while Instant::now() < deadline && !updated {
        for ev in watcher.poll_events(Instant::now()) {
            if let WatchEvent::TreeDirChanged(changed_dir) = ev {
                updated |= tree.invalidate_dir(&changed_dir);
            }
        }
        if !updated {
            thread::sleep(Duration::from_millis(20));
        }
    }

    assert!(
        updated,
        "external file creation should trigger TreeDirChanged"
    );
    assert!(
        tree.visible_paths().contains(&ext_file),
        "externally created file should appear without pressing R"
    );
    // Only `alpha/` should be rescanned (not `root` or `beta/`).
    assert_eq!(tree.dir_scan_count(), 1);

    // Deleting the file externally removes it from the tree without pressing `R`.
    fs::remove_file(&ext_file).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut removed = false;
    while Instant::now() < deadline && !removed {
        for ev in watcher.poll_events(Instant::now()) {
            if let WatchEvent::TreeDirChanged(changed_dir) = ev {
                removed |= tree.invalidate_dir(&changed_dir);
            }
        }
        if !removed {
            thread::sleep(Duration::from_millis(20));
        }
    }
    assert!(
        removed,
        "external file removal should trigger TreeDirChanged"
    );
    assert!(
        !tree.visible_paths().contains(&ext_file),
        "externally removed file should disappear without pressing R"
    );
}
