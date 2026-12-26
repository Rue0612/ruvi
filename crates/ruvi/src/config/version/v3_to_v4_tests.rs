//! Loading a file that asked for splits (decision 0050).

use std::fs;

use ruvi_core::placement::{WindowKind, WindowOpen};

use crate::config::RuviConfig;

const EVERY_KIND: [WindowKind; 4] = [
    WindowKind::Help,
    WindowKind::List,
    WindowKind::Split,
    WindowKind::Diff,
];

fn load(text: &str) -> (RuviConfig, Option<String>, String) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    fs::write(&path, text).unwrap();
    let (config, message) = RuviConfig::load_from_path(&path);
    (config, message, fs::read_to_string(&path).unwrap())
}

#[test]
fn old_split_values_are_removed_and_the_rest_stays() {
    let (config, message, written) = load(
        "config_version = 3\nnumber = false\n[windows]\nopen = \"split\" # like Vim\n\
         help = \"split\"\nlists = \"tab\"\nsplit = \"split\"\ndiff = \"split\"\n",
    );
    assert!(!config.number, "the other settings stay");
    assert!(message.unwrap().contains("migrated to config_version 4"));
    assert!(written.contains("lists = \"tab\""), "{written}");
    assert!(written.contains("diff = \"split\""), "{written}");
    assert!(!written.contains("open ="), "{written}");
    assert!(!written.contains("help ="), "{written}");
    assert!(!written.contains("\nsplit ="), "{written}");
    for kind in EVERY_KIND {
        let expected = if kind == WindowKind::Diff {
            WindowOpen::Split
        } else {
            WindowOpen::Tab
        };
        assert_eq!(config.windows.mode_for(kind), expected, "{kind:?}");
    }
}

#[test]
fn inline_windows_table_is_migrated_too() {
    let (config, _, written) =
        load("config_version = 3\nwindows = { open = \"split\", lists = \"tab\" }\n");
    assert!(!written.contains("open"), "{written}");
    assert_eq!(config.windows.mode_for(WindowKind::Split), WindowOpen::Tab);
}

#[test]
fn split_in_a_current_file_is_reported_and_only_windows_is_dropped() {
    let (config, message, written) =
        load("config_version = 4\nnumber = false\n[windows]\nopen = \"split\"\n");
    assert!(!config.number);
    assert_eq!(config.windows.mode_for(WindowKind::Split), WindowOpen::Tab);
    let message = message.unwrap();
    assert!(message.contains("no splits in the terminal"), "{message}");
    assert!(message.contains("ignored `windows`"), "{message}");
    assert!(written.contains("open = \"split\""), "never rewritten");
}
