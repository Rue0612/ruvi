use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use tempfile::{TempDir, tempdir};

use super::*;
use crate::disk_stamp::DiskStamp;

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
    assert!(matches!(err, IoError::Moved(..)), "{err}");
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
        assert!(matches!(err, IoError::Moved(..)), "{replaced}: {err}");
        assert_eq!(text(&editor, id), AGAIN);
        // Even when the other file holds the same text.
        fs::write(base.join("other/a"), AGAIN).unwrap();
        let err = editor.save_active(None, false).unwrap_err();
        assert!(matches!(err, IoError::Moved(..)), "{replaced}: {err}");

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

/// A link to nothing is another file too, for an open file and a new one.
#[test]
fn a_save_never_makes_the_file_a_new_link_leads_to() {
    for exists in [true, false] {
        let (_dir, base) = world();
        let (file, target) = (base.join("folder/b"), base.join("other/none"));
        if exists {
            fs::write(&file, MINE).unwrap();
        }
        let mut editor = EditorState::new();
        let id = editor.open_file(&file).unwrap();
        let _ = fs::remove_file(&file);
        symlink(&target, &file).unwrap();
        let err = editor.save_active(None, false).unwrap_err();
        assert!(matches!(err, IoError::Moved(..)), "{exists}: {err}");
        assert!(err.to_string().contains(target.to_str().unwrap()), "{err}");
        assert!(editor.reload_same_file(id).is_err());
        assert!(!target.exists());
    }
}

#[test]
fn a_link_of_the_user_stays_when_its_file_was_deleted() {
    let (_dir, base) = world();
    let (link, target) = (base.join("link"), base.join("folder/a"));
    symlink(&target, &link).unwrap();
    let mut editor = EditorState::new();
    editor.open_file(&link).unwrap();
    fs::remove_file(&target).unwrap();
    editor.save_active(None, false).unwrap();
    assert!(link.is_symlink());
    assert_eq!(fs::read_to_string(&target).unwrap(), MINE);
}

#[test]
fn a_resolved_path_is_only_a_plain_file() {
    let (_dir, base) = world();
    let mut editor = EditorState::new();
    let pipe = base.join("pipe");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    assert!(editor.open_real_file_hidden(&pipe).is_err());
    assert!(editor.open_real_file_hidden(&base.join("folder")).is_err());
    assert_eq!(DiskStamp::read(&pipe), DiskStamp::Unknown);
}
