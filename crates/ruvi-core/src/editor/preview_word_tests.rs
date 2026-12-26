use std::path::PathBuf;
use std::time::{Duration, Instant};

use tempfile::TempDir;

use super::*;

const HOLD: Duration = Duration::from_secs(2);

/// Two files named on the command line and a third one only looked at.
fn looking_at_a_file(animate: bool) -> (EditorState, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let mut editor = EditorState::new();
    editor.set_preview_word(animate, HOLD);
    editor.open_text("x", Some(PathBuf::from("main.rs")));
    let _ = editor.new_tab();
    editor.open_text("x", Some(PathBuf::from("user.rs")));
    look_at(&mut editor, &dir, "third.rs");
    (editor, dir)
}

fn look_at(editor: &mut EditorState, dir: &TempDir, name: &str) {
    let path = dir.path().join(name);
    std::fs::write(&path, "x\n").unwrap();
    editor.open_file(&path).unwrap();
}

fn word(editor: &EditorState) -> &'static str {
    let tabs = editor.tab_snapshots();
    tabs.iter()
        .find(|tab| tab.preview)
        .map_or("", |tab| tab.preview_word)
}

fn at(start: Instant, millis: u64) -> Instant {
    start + Duration::from_millis(millis)
}

#[test]
fn the_word_is_typed_holds_and_is_erased() {
    let (mut editor, _dir) = looking_at_a_file(true);
    let start = Instant::now();
    assert!(!editor.advance_preview_word(start));
    assert_eq!(word(&editor), "");
    for (millis, shown) in [
        (60, "p"),
        (120, "pr"),
        (420, "preview"),
        (2419, "preview"),
        (2420, "previe"),
        (2460, "previ"),
        (2620, "p"),
    ] {
        editor.advance_preview_word(at(start, millis));
        assert_eq!(word(&editor), shown, "at {millis} ms");
    }
    assert!(editor.advance_preview_word(at(start, 2660)));
    assert_eq!(word(&editor), "");
    assert_eq!(editor.animation_wait(start), None, "idle at rest");
}

#[test]
fn it_wakes_only_when_the_word_changes() {
    let (mut editor, _dir) = looking_at_a_file(true);
    let start = Instant::now();
    editor.advance_preview_word(start);
    assert_eq!(
        editor.animation_wait(start),
        Some(Duration::from_millis(60))
    );
    editor.advance_preview_word(at(start, 420));
    assert_eq!(editor.animation_wait(at(start, 420)), Some(HOLD));
}

#[test]
fn a_key_skips_it_and_the_next_file_plays_it_again() {
    let (mut editor, dir) = looking_at_a_file(true);
    let start = Instant::now();
    editor.advance_preview_word(start);
    editor.advance_preview_word(at(start, 420));
    editor.skip_preview_word();
    assert!(editor.advance_preview_word(at(start, 430)), "redraws");
    assert_eq!(word(&editor), "");
    assert_eq!(editor.animation_wait(Instant::now()), None);

    look_at(&mut editor, &dir, "fourth.rs");
    editor.advance_preview_word(at(start, 1000));
    editor.advance_preview_word(at(start, 1060));
    assert_eq!(word(&editor), "p");
}

#[test]
fn the_mouse_over_the_tab_brings_the_word_back() {
    let (mut editor, _dir) = looking_at_a_file(true);
    let tab = editor
        .tab_snapshots()
        .iter()
        .find(|t| t.preview)
        .unwrap()
        .id;
    editor.set_hovered_tab(Some(tab));
    assert_eq!(word(&editor), "preview");
}

#[test]
fn without_animation_the_word_stays_and_nothing_wakes() {
    let (mut editor, _dir) = looking_at_a_file(false);
    assert!(!editor.advance_preview_word(Instant::now()));
    assert_eq!(word(&editor), "preview");
    assert_eq!(editor.animation_wait(Instant::now()), None);
}
