//! A review never proposes a change to Git's own files (decision 0040).

use std::fs;
use std::path::Path;

use ruvi_core::editor::EditorState;
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::{
    BufferRef, PERMISSION_DENIED, Position, ReviewFileChange, ReviewLayout, ReviewProposeParams,
    TextEdit,
};
use tempfile::{TempDir, tempdir};

use super::PluginReviews;
use crate::external_plugins::roots::Root;

fn change(path: Option<&str>, buffer: Option<u64>) -> ReviewFileChange {
    ReviewFileChange {
        path: path.map(str::to_owned),
        buffer: buffer.map(BufferRef),
        version: None,
        delete: false,
        edits: vec![TextEdit {
            start: Position { line: 0, col: 0 },
            end: Position { line: 0, col: 0 },
            text: "NEW\n".to_owned(),
        }],
        base: None,
    }
}

/// A project with a repository in `.git`.
fn project() -> TempDir {
    let dir = tempdir().unwrap();
    let git = dir.path().join(".git");
    for folder in ["objects", "refs", "hooks"] {
        fs::create_dir_all(git.join(folder)).unwrap();
    }
    fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(git.join("config"), "[core]\n").unwrap();
    fs::write(dir.path().join("a.rs"), "a\n").unwrap();
    dir
}

fn propose(
    root: &Path,
    editor: &mut EditorState,
    changes: Vec<ReviewFileChange>,
) -> Result<(), ResponseError> {
    let params = ReviewProposeParams {
        title: None,
        description: None,
        layout: ReviewLayout::SideBySide,
        changes,
        pull_request: None,
        list: None,
    };
    let mut reviews = PluginReviews::default();
    let answer = reviews.propose(
        "agent",
        &params,
        editor,
        &[Root::at_real(root.to_path_buf())],
    );
    assert_eq!(reviews.store().active().is_some(), answer.is_ok());
    answer.map(|_| ())
}

#[track_caller]
fn refused(root: &Path, editor: &mut EditorState, changes: Vec<ReviewFileChange>, name: &str) {
    let err = propose(root, editor, changes).unwrap_err();
    assert_eq!(err.code, PERMISSION_DENIED);
    assert_eq!(
        err.message,
        format!("`{name}` belongs to Git: a review can't change it")
    );
}

#[test]
fn git_files_are_refused_by_path() {
    let dir = project();
    let absolute = dir.path().join(".git/config").display().to_string();
    for path in [
        ".git/config",
        ".git/hooks/pre-commit",
        ".GIT/config",
        "src/../.git/config",
        "vendor/lib/.git",
        "vendor/lib/.git/config",
        absolute.as_str(),
    ] {
        let mut editor = EditorState::new();
        refused(
            dir.path(),
            &mut editor,
            vec![change(Some(path), None)],
            path,
        );
    }
}

#[test]
fn one_git_file_refuses_the_whole_review() {
    let dir = project();
    let changes = vec![
        change(Some("a.rs"), None),
        change(Some(".git/config"), None),
    ];
    refused(dir.path(), &mut EditorState::new(), changes, ".git/config");
}

#[test]
fn a_path_through_git_that_leaves_it_is_fine() {
    let dir = project();
    let changes = vec![change(Some(".git/../a.rs"), None)];
    propose(dir.path(), &mut EditorState::new(), changes).unwrap();
}

/// The buffer is what gets changed, whatever path comes with it.
#[test]
fn an_open_git_file_is_refused_with_or_without_another_path() {
    let dir = project();
    let mut editor = EditorState::new();
    let config = dir.path().join(".git/config");
    let id = editor.open_file(&config).unwrap().0;
    let name = config.display().to_string();
    for path in [None, Some("a.rs")] {
        refused(dir.path(), &mut editor, vec![change(path, Some(id))], &name);
    }
}

#[cfg(unix)]
#[test]
fn links_into_git_are_refused() {
    use std::os::unix::fs::symlink;

    let dir = project();
    symlink(".git", dir.path().join("folder")).unwrap();
    symlink(".git/config", dir.path().join("file")).unwrap();
    for path in ["folder/config", "folder/hooks/pre-commit", "file"] {
        let mut editor = EditorState::new();
        refused(
            dir.path(),
            &mut editor,
            vec![change(Some(path), None)],
            path,
        );
    }

    let mut editor = EditorState::new();
    let link = dir.path().join("file");
    let id = editor.open_file(&link).unwrap().0;
    let name = link.display().to_string();
    refused(dir.path(), &mut editor, vec![change(None, Some(id))], &name);
}

/// Saving the buffer of such a link would create its target.
#[cfg(unix)]
#[test]
fn a_link_to_nothing_is_refused() {
    use std::os::unix::fs::symlink;

    let dir = project();
    let link = dir.path().join("new");
    symlink(".git/hooks/pre-commit", &link).unwrap();
    let mut editor = EditorState::new();
    let id = editor.open_file(&link).unwrap().0;
    for change in [change(Some("new"), None), change(None, Some(id))] {
        let err = propose(dir.path(), &mut editor, vec![change]).unwrap_err();
        assert_eq!(err.code, PERMISSION_DENIED);
        assert!(err.message.contains("a link that leads nowhere"));
    }
}

/// `git init --separate-git-dir`, or a `.git` that is a link.
#[cfg(unix)]
#[test]
fn a_git_directory_with_another_name_is_refused() {
    use std::os::unix::fs::symlink;

    let dir = project();
    fs::rename(dir.path().join(".git"), dir.path().join("store")).unwrap();
    symlink("store", dir.path().join(".git")).unwrap();
    for path in [".git/config", "store/config", "store/hooks/pre-commit"] {
        let mut editor = EditorState::new();
        refused(
            dir.path(),
            &mut editor,
            vec![change(Some(path), None)],
            path,
        );
    }
}
