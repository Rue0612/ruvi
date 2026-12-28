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

#[test]
fn a_link_is_an_existing_file_for_a_save_under_its_name() {
    let (dir, _) = world();
    let (link, target) = (dir.path().join("new.txt"), dir.path().join("target.txt"));
    symlink(&target, &link).unwrap();
    let mut buffer = Buffer::new();

    let refused = crate::io::save_file(&mut buffer, Some(&link), false);
    assert!(matches!(refused, Err(IoError::Exists(_))), "{refused:?}");
    assert!(!target.exists());

    crate::io::save_file(&mut buffer, Some(&link), true).unwrap();
    assert!(target.exists() && link.is_symlink());
}

#[test]
fn a_loop_of_links_is_called_one() {
    let (dir, _) = world();
    let link = dir.path().join("loop");
    symlink(&link, &link).unwrap();
    let mut buffer = Buffer::new();

    let opened = crate::io::load_file(&link).unwrap_err().to_string();
    let saved = crate::io::save_file(&mut buffer, Some(&link), true);
    for message in [opened, saved.unwrap_err().to_string()] {
        assert!(message.contains("too many levels"), "{message}");
    }
}

/// Another process can see other files under the same names, so the text of
/// its links says nothing here.
#[cfg(target_os = "linux")]
#[test]
fn the_folders_of_another_process_are_read_but_not_saved_to() {
    let (dir, _) = world();
    let file = dir.path().join("theirs.txt");
    fs::write(&file, "theirs\n").unwrap();
    let mut other = std::process::Command::new("sleep")
        .arg("60")
        .current_dir(dir.path())
        .spawn()
        .unwrap();
    let path = PathBuf::from(format!("/proc/{}/cwd/theirs.txt", other.id()));

    let mut buffer = crate::io::load_file(&path).unwrap();
    let saved = crate::io::save_file(&mut buffer, None, true);
    let real = buffer.real_path().map(Path::to_path_buf);
    other.kill().unwrap();
    other.wait().unwrap();

    assert_eq!(buffer.rope().to_string(), "theirs\n");
    assert!(
        matches!(saved, Err(IoError::ThroughProcess(_))),
        "{saved:?}"
    );
    // Not a path in any folder of a plugin.
    assert_eq!(real, Some(path));
}

/// Text piped in, as in `ruvi <(command)`, has a path with no file on the disk.
#[cfg(target_os = "linux")]
#[test]
fn an_open_file_without_a_name_is_read() {
    use std::io::{Seek, Write};
    use std::os::fd::AsRawFd;

    let mut file = tempfile::tempfile().unwrap();
    file.write_all(b"piped\n").unwrap();
    file.rewind().unwrap();
    let path = PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));

    let buffer = crate::io::load_file(&path).unwrap();

    assert_eq!(buffer.rope().to_string(), "piped\n");
}

#[test]
fn a_buffer_knows_that_its_link_leads_nowhere() {
    let (dir, _) = world();
    let link = dir.path().join("new.txt");
    symlink("missing.txt", &link).unwrap();
    // As the user can type it, from the folder the tests run in.
    let here = std::env::current_dir().unwrap();
    let up: PathBuf = here.components().skip(1).map(|_| "..").collect();
    let typed = up.join(link.strip_prefix("/").unwrap());

    for path in [&link, &typed] {
        let buffer = crate::io::load_file(path).unwrap();
        assert!(buffer.led().unwrap().nowhere, "{}", path.display());
    }
    // A plugin that replaces the link learns nothing from the buffer.
    let target = dir.path().join("a.txt");
    fs::write(&target, "").unwrap();
    fs::remove_file(&link).unwrap();
    symlink(&target, &link).unwrap();
    let buffer = crate::io::load_file(&link).unwrap();
    let before = buffer.led();
    fs::remove_file(&link).unwrap();
    symlink(dir.path().join("none/../a.txt"), &link).unwrap();
    assert_eq!(buffer.led(), before);
    assert!(!before.unwrap().nowhere);
}
