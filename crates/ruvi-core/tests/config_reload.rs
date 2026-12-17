//! Config hot reload: the watcher reports `config.toml`, and new window options reach
//! every open window.

use std::fs;
use std::time::{Duration, Instant};

use ruvi_core::editor::{EditorState, WindowOptions};
use ruvi_core::layout::SplitAxis;
use ruvi_core::watcher::{DEFAULT_DEBOUNCE, FileWatcher, WatchEvent, normalize_watch_path};

/// How long a test waits for the operating system to report a change.
const WAIT: Duration = Duration::from_secs(5);

fn poll_until(watcher: &mut FileWatcher, done: impl Fn(&[WatchEvent]) -> bool) -> Vec<WatchEvent> {
    let start = Instant::now();
    let mut seen = Vec::new();
    while start.elapsed() < WAIT && !done(&seen) {
        seen.extend(watcher.poll_events(Instant::now()));
        std::thread::sleep(Duration::from_millis(20));
    }
    seen
}

/// Saving `config.toml` is reported once, as `ConfigChanged`, even though the
/// watch is on its directory (editors replace the file), and a sibling file is not reported.
#[test]
fn saving_config_toml_is_reported_and_other_files_are_not() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    fs::write(&config, "number = true\n").unwrap();
    let mut watcher = FileWatcher::new(DEFAULT_DEBOUNCE, None).unwrap();
    watcher.watch_config_file(&config).unwrap();

    fs::write(dir.path().join("other.toml"), "x = 1\n").unwrap();
    fs::write(&config, "number = false\n").unwrap();

    let want = WatchEvent::ConfigChanged(normalize_watch_path(&config));
    let seen = poll_until(&mut watcher, |seen| seen.contains(&want));
    assert_eq!(seen, [want]);
}

/// A config file that does not exist yet is still picked up when it is created.
#[test]
fn creating_config_toml_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    let mut watcher = FileWatcher::new(DEFAULT_DEBOUNCE, None).unwrap();
    watcher.watch_config_file(&config).unwrap();

    fs::write(&config, "number = false\n").unwrap();

    let want = WatchEvent::ConfigChanged(normalize_watch_path(&config));
    assert!(poll_until(&mut watcher, |seen| seen.contains(&want)).contains(&want));
}

/// Reload gives every window the new options, but a window whose `tabstop` came from its
/// file's `.editorconfig` keeps it unless the config's own `tabstop` changed.
#[test]
fn new_options_reach_every_window_and_keep_editorconfig_tabstop() {
    let mut editor = EditorState::new();
    editor.open_text("a\n", None);
    let first = editor.active_window().id;
    editor.window_options_mut().tabstop = 3; // from an `.editorconfig`
    let second = editor.split_active(SplitAxis::Vertical, true);

    let old = WindowOptions::default();
    let new = WindowOptions {
        number: !old.number,
        ..old.clone()
    };
    editor.apply_options_to_all_windows(old.tabstop, &new);
    for id in [first, second] {
        assert_eq!(editor.window(id).unwrap().options.number, new.number);
    }
    assert_eq!(editor.window(first).unwrap().options.tabstop, 3);

    let changed = WindowOptions { tabstop: 2, ..new };
    editor.apply_options_to_all_windows(old.tabstop, &changed);
    for id in [first, second] {
        assert_eq!(editor.window(id).unwrap().options.tabstop, 2);
    }
}
