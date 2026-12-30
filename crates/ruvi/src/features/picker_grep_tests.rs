//! Tests of the text search over the open files (`<leader>s/`).

use std::fs;
use std::path::{Path, PathBuf};

use ruvi_core::coords::ByteIdx;
use ruvi_core::layout::SplitAxis;
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};

use super::super::Hooks;
use super::*;

/// A picker of the project `dir`, over the open files of `editor`.
fn open(dir: &Path, editor: &EditorState) -> Picker {
    let mut picker = Picker::new(dir.to_path_buf(), false, Hooks::default());
    picker.open_grep_open(editor);
    picker
}

fn search(picker: &mut Picker, query: &str) {
    query.clone_into(&mut picker.query);
    picker.refilter();
    picker.wait_for_idle();
}

fn accepted(picker: &Picker) -> Option<(PathBuf, usize, usize)> {
    match picker.source.as_ref()?.accept(picker.selected)? {
        HostRequest::OpenFileAt { path, row, col } => Some((path, row, col)),
        _ => None,
    }
}

/// `a.rs` and `b.rs` are open, in that order; `c.rs` is only on the disk.
fn project() -> (tempfile::TempDir, EditorState) {
    let dir = tempfile::tempdir().unwrap();
    let mut editor = EditorState::new();
    for (name, text) in [
        ("c.rs", "let user = 3;\n"),
        ("a.rs", "\nlet user = 1;\n"),
        ("b.rs", "let User = 2;\n"),
    ] {
        let path = dir.path().join(name);
        fs::write(&path, text).unwrap();
        if name != "c.rs" {
            let id = editor.open_file(&path).unwrap();
            editor.pin(id);
        }
    }
    (dir, editor)
}

#[test]
fn only_the_open_files_are_searched_the_active_one_first() {
    let (dir, editor) = project();
    let mut picker = open(dir.path(), &editor);
    search(&mut picker, "user");
    assert_eq!(picker.grep_lines(), [("b.rs", 1), ("a.rs", 2)]);
    // Smart case, as in the search of the project.
    search(&mut picker, "User");
    assert_eq!(picker.grep_lines(), [("b.rs", 1)]);
    assert_eq!(accepted(&picker), Some((dir.path().join("b.rs"), 0, 4)));
}

/// Why: the place on the disk would be another one.
#[test]
fn text_that_is_not_saved_is_found_where_it_is_now() {
    let (dir, mut editor) = project();
    let edit = Edit::new(ByteIdx(0), ByteIdx(0), "// \u{e9} fresh\r\n");
    let edit = ChangeSet::single(edit, editor.active_buffer().rope()).unwrap();
    let edit = Transaction::new(edit, None, None, None, TxOrigin::User);
    editor.commit_active(edit).unwrap();
    let mut picker = open(dir.path(), &editor);
    search(&mut picker, "fresh");
    assert_eq!(accepted(&picker), Some((dir.path().join("b.rs"), 0, 6)));
    let rows = picker.source.as_ref().unwrap().rows(0..1, "fresh");
    let shown: String = rows[0].spans.iter().map(|s| s.text.as_ref()).collect();
    assert_eq!(shown, "b.rs:1  // \u{e9} fresh", "without the line break");
    drop(rows);
    search(&mut picker, "User");
    assert_eq!(picker.grep_lines(), [("b.rs", 2)]);
}

#[test]
fn a_file_outside_the_project_opens_too() {
    let (dir, editor) = project();
    let mut picker = open(Path::new("/elsewhere"), &editor);
    search(&mut picker, "User");
    assert_eq!(accepted(&picker), Some((dir.path().join("b.rs"), 0, 4)));
}

/// Why: a tab shows the name of one of its files only.
#[test]
fn both_files_side_by_side_in_one_tab_are_searched() {
    let (dir, mut editor) = project();
    let first = editor.buffer_of_file(&dir.path().join("a.rs")).unwrap();
    let both = editor.active_tab_id();
    editor.split_active(SplitAxis::Vertical, true);
    editor.switch_buffer(first);
    let tabs: Vec<_> = editor.tabs().keys().copied().collect();
    for tab in tabs.into_iter().filter(|&tab| tab != both) {
        editor.close_tab_by_id(tab).unwrap();
    }
    let mut picker = open(dir.path(), &editor);
    search(&mut picker, "user");
    assert_eq!(picker.grep_lines(), [("a.rs", 2), ("b.rs", 1)]);
}

/// Why: a scan of the project that ends late would put all its files here.
#[test]
fn a_scan_of_the_project_changes_nothing() {
    let (dir, editor) = project();
    let mut picker = Picker::new(dir.path().to_path_buf(), false, Hooks::default());
    picker.open_grep();
    picker.open_grep_open(&editor);
    picker.wait_for_idle();
    search(&mut picker, "user");
    assert_eq!(picker.grep_lines().len(), 2);
}

#[test]
fn without_a_file_open_it_says_so() {
    let picker = open(Path::new("/p"), &EditorState::new());
    let source = picker.source.as_ref().unwrap();
    assert!(matches!(source.display_state(""), DisplayState::Empty(_)));
}

#[test]
fn the_last_search_comes_back_as_this_one() {
    let (dir, editor) = project();
    let mut picker = open(dir.path(), &editor);
    search(&mut picker, "user");
    picker.close();
    let last = picker.last_search().unwrap();
    assert_eq!(last.command, OPEN_GREP_COMMAND);
}
