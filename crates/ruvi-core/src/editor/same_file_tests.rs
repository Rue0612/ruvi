use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use tempfile::{TempDir, tempdir};

use super::*;

const MINE: &str = "mine\n";
const OTHER: &str = "other\n";
const AGAIN: &str = "again\n";

/// Files `folder/a` and `other/a`.
fn world() -> (TempDir, PathBuf) {
    let dir = tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    for (folder, text) in [("folder", MINE), ("other", OTHER)] {
        fs::create_dir(base.join(folder)).unwrap();
        fs::write(base.join(folder).join("a"), text).unwrap();
    }
    (dir, base)
}

fn text(editor: &EditorState, id: BufferId) -> String {
    editor.buffer(id).unwrap().rope().to_string()
}

#[test]
fn a_resolved_path_is_opened_without_following_links() {
    let (_dir, base) = world();
    let mut editor = EditorState::new();
    let file = base.join("folder/a");
    let id = editor.open_real_file_hidden(&file).unwrap();
    assert_eq!(text(&editor, id), MINE);
    assert_eq!(editor.open_real_file_hidden(&file).unwrap(), id);
    symlink(base.join("other"), base.join("link")).unwrap();
    let err = editor
        .open_real_file_hidden(&base.join("link/a"))
        .unwrap_err();
    assert!(matches!(err, IoError::Moved(_)), "{err}");
}

/// The file itself, or its folder, becomes a link to another one.
#[test]
fn autoread_and_save_stay_with_the_file_that_was_opened() {
    for (replaced, other) in [("folder/a", "other/a"), ("folder", "other")] {
        let (_dir, base) = world();
        let mut editor = EditorState::new();
        let id = editor.open_file(&base.join("folder/a")).unwrap();
        fs::write(base.join("folder/a"), AGAIN).unwrap();
        assert!(editor.reload_same_file(id).unwrap());
        assert_eq!(text(&editor, id), AGAIN);

        fs::rename(base.join(replaced), base.join("moved")).unwrap();
        symlink(base.join(other), base.join(replaced)).unwrap();
        let err = editor.reload_same_file(id).unwrap_err();
        assert!(matches!(err, IoError::Moved(_)), "{replaced}: {err}");
        assert_eq!(text(&editor, id), AGAIN);
        // Even when the other file holds the same text.
        fs::write(base.join("other/a"), AGAIN).unwrap();
        let err = editor.save_active(None, false).unwrap_err();
        assert!(matches!(err, IoError::Moved(_)), "{replaced}: {err}");

        // The user can say that it is the one they mean.
        editor.reload_buffer_from_disk(id).unwrap();
        assert!(editor.reload_same_file(id).unwrap());
        editor.save_active(None, false).unwrap();
    }
}

#[test]
fn a_file_opened_through_a_link_of_the_user_reloads_and_saves() {
    let (_dir, base) = world();
    symlink(base.join("folder/a"), base.join("link")).unwrap();
    let mut editor = EditorState::new();
    let id = editor.open_file(&base.join("link")).unwrap();
    fs::write(base.join("folder/a"), AGAIN).unwrap();
    assert!(editor.reload_same_file(id).unwrap());
    assert_eq!(text(&editor, id), AGAIN);
    editor.save_active(None, false).unwrap();
    assert!(base.join("link").is_symlink());

    // A new file, saved for the first time and then again.
    editor.open_file(&base.join("new/b")).unwrap();
    fs::create_dir(base.join("new")).unwrap();
    editor.save_active(None, false).unwrap();
    editor.save_active(None, false).unwrap();
}
