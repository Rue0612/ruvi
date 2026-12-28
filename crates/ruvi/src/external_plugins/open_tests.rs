use std::fs;

use ruvi_core::editor::EditorState;
use ruvi_protocols::jsonrpc::error_codes;
use ruvi_protocols::plugin::{EditorOpenParams, OpenTarget, PERMISSION_DENIED};
use tempfile::tempdir;

use super::*;

fn open_params(path: impl Into<String>) -> EditorOpenParams {
    EditorOpenParams {
        path: path.into(),
        line: None,
        col: None,
        target: OpenTarget::Current,
        focus: true,
    }
}

fn cursor_line_col(editor: &EditorState, win_id: ruvi_core::editor::WindowId) -> (usize, usize) {
    let win = editor.window(win_id).unwrap();
    let rope = editor.buffer(win.buffer_id).unwrap().rope();
    let ch = win.cursor.0.min(rope.len_chars());
    let line = rope.char_to_line(ch);
    (line, ch - rope.line_to_char(line))
}

// Why: plugins routinely open project files using paths relative to project_root.
#[test]
fn opens_relative_and_absolute_paths_inside_project_root() {
    let project = tempdir().unwrap();
    let file = project.path().join("src").join("lib.rs");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "fn alpha() {}\n").unwrap();

    let mut editor = EditorState::new();
    let roots = [Root::at_real(project.path().to_path_buf())];

    let rel = handle_editor_open(
        &mut editor,
        &open_params("src/lib.rs"),
        Some(project.path()),
        &roots,
    )
    .unwrap();
    let abs = handle_editor_open(
        &mut editor,
        &open_params(file.to_string_lossy().into_owned()),
        Some(project.path()),
        &roots,
    )
    .unwrap();

    assert_eq!(rel.buffer, abs.buffer);
    assert_eq!(editor.active_buffer_id().0, rel.buffer.0);
    assert_eq!(editor.active_buffer().rope().to_string(), "fn alpha() {}\n");
}

// Why: plugins may open artifacts in their own data_dir or in another active tab's root.
#[test]
fn opens_files_in_data_dir_and_extra_tab_root() {
    let project = tempdir().unwrap();
    let data_dir = tempdir().unwrap();
    let tab_root = tempdir().unwrap();

    let data_file = data_dir.path().join("notes.md");
    let tab_file = tab_root.path().join("worktree.rs");
    fs::write(&data_file, "notes\n").unwrap();
    fs::write(&tab_file, "fn wt() {}\n").unwrap();

    let mut editor = EditorState::new();
    let roots = [
        Root::at_real(project.path().to_path_buf()),
        Root::at_real(data_dir.path().to_path_buf()),
        Root::at_real(tab_root.path().to_path_buf()),
    ];

    let r1 = handle_editor_open(
        &mut editor,
        &open_params(data_file.to_string_lossy().into_owned()),
        Some(project.path()),
        &roots,
    )
    .unwrap();
    let r2 = handle_editor_open(
        &mut editor,
        &open_params(tab_file.to_string_lossy().into_owned()),
        Some(project.path()),
        &roots,
    )
    .unwrap();

    assert_ne!(r1.buffer, r2.buffer);
    assert_eq!(editor.active_buffer_id().0, r2.buffer.0);
}

// Why: security boundary must block absolute paths outside roots and `..` traversal.
#[test]
fn rejects_paths_outside_allowed_roots_and_traversal_with_permission_denied() {
    let parent = tempdir().unwrap();
    let project = parent.path().join("proj");
    let outside = parent.path().join("outside");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(&outside).unwrap();
    let secret = outside.join("secret.txt");
    fs::write(&secret, "top secret\n").unwrap();

    let mut editor = EditorState::new();
    let roots = [Root::at_real(project.clone())];

    // Absolute outside path.
    let err = handle_editor_open(
        &mut editor,
        &open_params(secret.to_string_lossy().into_owned()),
        Some(&project),
        &roots,
    )
    .unwrap_err();
    assert_eq!(err.code, PERMISSION_DENIED);

    // Relative `../` traversal escape.
    let err = handle_editor_open(
        &mut editor,
        &open_params("../outside/secret.txt"),
        Some(&project),
        &roots,
    )
    .unwrap_err();
    assert_eq!(err.code, PERMISSION_DENIED);

    // System file like `/etc/passwd` when present.
    if std::path::Path::new("/etc/passwd").exists() {
        let err = handle_editor_open(
            &mut editor,
            &open_params("/etc/passwd"),
            Some(&project),
            &roots,
        )
        .unwrap_err();
        assert_eq!(err.code, PERMISSION_DENIED);
    }
}

// Why: a symlink inside project_root pointing outside must not bypass the path boundary.
#[cfg(unix)]
#[test]
fn rejects_symlink_escape_with_permission_denied() {
    use std::os::unix::fs::symlink;

    let parent = tempdir().unwrap();
    let project = parent.path().join("proj");
    let outside = parent.path().join("outside");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(&outside).unwrap();
    let target = outside.join("secret.txt");
    fs::write(&target, "secret\n").unwrap();
    let link = project.join("escape.txt");
    symlink(&target, &link).unwrap();

    let mut editor = EditorState::new();
    let roots = [Root::at_real(project.clone())];

    let err = handle_editor_open(
        &mut editor,
        &open_params("escape.txt"),
        Some(&project),
        &roots,
    )
    .unwrap_err();
    assert_eq!(err.code, PERMISSION_DENIED);
}

// Why: an already-open buffer outside allowed roots may still be focused/jumped to.
#[test]
fn allows_path_outside_roots_if_already_open_in_editor() {
    let project = tempdir().unwrap();
    let outside = tempdir().unwrap();
    let file = outside.path().join("opened.txt");
    fs::write(&file, "line0\nline1\n").unwrap();

    let mut editor = EditorState::new();
    let existing = editor.open_file(&file).unwrap();
    let roots = [Root::at_real(project.path().to_path_buf())];

    let res = handle_editor_open(
        &mut editor,
        &EditorOpenParams {
            path: file.to_string_lossy().into_owned(),
            line: Some(1),
            col: Some(2),
            target: OpenTarget::Current,
            focus: true,
        },
        Some(project.path()),
        &roots,
    )
    .unwrap();

    assert_eq!(res.buffer.0, existing.0);
    assert_eq!(cursor_line_col(&editor, editor.active_window_id()), (1, 2));
}

// Why: missing files, empty/NUL paths, and directories must fail with INVALID_PARAMS.
#[test]
fn rejects_missing_empty_nul_and_directory_targets_with_invalid_params() {
    let project = tempdir().unwrap();
    let subdir = project.path().join("sub");
    fs::create_dir_all(&subdir).unwrap();

    let mut editor = EditorState::new();
    let roots = [Root::at_real(project.path().to_path_buf())];

    for bad in ["", "bad\0name", "does-not-exist.rs", "sub"] {
        let err = handle_editor_open(&mut editor, &open_params(bad), Some(project.path()), &roots)
            .unwrap_err();
        assert_eq!(err.code, error_codes::INVALID_PARAMS, "input: {bad:?}");
    }
}

// Why: 0-based line/col must count Unicode chars and clamp safely past EOF/EOL.
#[test]
fn positions_cursor_in_chars_and_clamps_out_of_bounds() {
    let project = tempdir().unwrap();
    let file = project.path().join("utf8.txt");
    fs::write(&file, "héllo\n🦀rust\n").unwrap();

    let mut editor = EditorState::new();
    let roots = [Root::at_real(project.path().to_path_buf())];

    // Exact multi-byte char column on line 1 (`'r'` is char col 1 after `'🦀'`).
    handle_editor_open(
        &mut editor,
        &EditorOpenParams {
            path: "utf8.txt".to_owned(),
            line: Some(1),
            col: Some(1),
            target: OpenTarget::Current,
            focus: true,
        },
        Some(project.path()),
        &roots,
    )
    .unwrap();
    assert_eq!(cursor_line_col(&editor, editor.active_window_id()), (1, 1));

    // Past EOF line and past EOL column clamp to last real line and line content length.
    handle_editor_open(
        &mut editor,
        &EditorOpenParams {
            path: "utf8.txt".to_owned(),
            line: Some(999),
            col: Some(999),
            target: OpenTarget::Current,
            focus: true,
        },
        Some(project.path()),
        &roots,
    )
    .unwrap();
    assert_eq!(cursor_line_col(&editor, editor.active_window_id()), (1, 5));
}

// Why: Tab and Split targets must honor both focus=true and focus=false while
// still applying cursor position to the newly opened window.
#[test]
fn supports_tab_and_split_targets_with_focus_true_and_false() {
    let project = tempdir().unwrap();
    let f1 = project.path().join("a.rs");
    let f2 = project.path().join("b.rs");
    let f3 = project.path().join("c.rs");
    fs::write(&f1, "a0\na1\n").unwrap();
    fs::write(&f2, "b0\nb1\n").unwrap();
    fs::write(&f3, "c0\nc1\n").unwrap();

    let mut editor = EditorState::new();
    let roots = [Root::at_real(project.path().to_path_buf())];
    let b1 = editor.open_file(&f1).unwrap();
    let orig_tab = editor.active_tab_id();
    let orig_win = editor.active_window_id();

    // Tab with focus: false keeps original tab/window active.
    let res_tab = handle_editor_open(
        &mut editor,
        &EditorOpenParams {
            path: "b.rs".to_owned(),
            line: Some(1),
            col: Some(1),
            target: OpenTarget::Tab,
            focus: false,
        },
        Some(project.path()),
        &roots,
    )
    .unwrap();
    assert_eq!(editor.tab_count(), 2);
    assert_eq!(editor.active_tab_id(), orig_tab);
    assert_eq!(editor.active_window_id(), orig_win);
    assert_eq!(editor.active_buffer_id(), b1);

    let new_tab_id = *editor.tab_order().iter().find(|&&t| t != orig_tab).unwrap();
    let new_tab_win = editor.tabs()[&new_tab_id][0];
    assert_eq!(
        editor.window(new_tab_win).unwrap().buffer_id.0,
        res_tab.buffer.0
    );
    assert_eq!(cursor_line_col(&editor, new_tab_win), (1, 1));

    // Split with focus: false creates a second window in orig_tab without moving focus.
    let res_split = handle_editor_open(
        &mut editor,
        &EditorOpenParams {
            path: "c.rs".to_owned(),
            line: Some(1),
            col: Some(2),
            target: OpenTarget::Split,
            focus: false,
        },
        Some(project.path()),
        &roots,
    )
    .unwrap();
    assert_eq!(editor.active_tab_window_count(), 2);
    assert_eq!(editor.active_window_id(), orig_win);
    let split_win = *editor.tabs()[&orig_tab]
        .iter()
        .find(|&&w| w != orig_win)
        .unwrap();
    assert_eq!(
        editor.window(split_win).unwrap().buffer_id.0,
        res_split.buffer.0
    );
    assert_eq!(cursor_line_col(&editor, split_win), (1, 2));

    // Tab with focus: true goes to the tab the file already has.
    let res_focus = handle_editor_open(
        &mut editor,
        &EditorOpenParams {
            path: "b.rs".to_owned(),
            line: Some(0),
            col: Some(1),
            target: OpenTarget::Tab,
            focus: true,
        },
        Some(project.path()),
        &roots,
    )
    .unwrap();
    assert_eq!(editor.tab_count(), 2);
    assert_eq!(editor.active_tab_id(), new_tab_id);
    assert_eq!(editor.active_buffer_id().0, res_focus.buffer.0);
    assert_eq!(cursor_line_col(&editor, editor.active_window_id()), (0, 1));
}

/// A file opened from a plugin's tab keeps that tab's root for the file tree
/// and the picker, and gives the plugin nothing.
#[test]
fn a_file_opened_from_a_plugin_tab_follows_its_root() {
    use ruvi_core::tab_context::{TabContext, TabContextMap};

    use crate::external_plugins::tabs::{follow_opened_files, tab_roots};

    let root = tempdir().unwrap();
    let outside = tempdir().unwrap();
    let inside = root.path().join("a.rs");
    let other = outside.path().join("b.rs");
    fs::write(&inside, "a\n").unwrap();
    fs::write(&other, "b\n").unwrap();
    let mut editor = EditorState::new();
    let chat = editor.active_buffer_id();
    editor.set_scratch(chat);
    let plugin_tab = editor.active_tab_id();
    let mut tabs = TabContextMap::new();
    let context = TabContext {
        root: root.path().to_path_buf(),
        title: Some("Chat".to_owned()),
        owner_plugin: Some("harness".to_owned()),
    };
    tabs.insert(plugin_tab, context);

    let kept = editor.open_file(&inside).unwrap();
    editor.pin(kept);
    let inside_tab = editor.active_tab_id();
    editor.switch_tab(plugin_tab);
    editor.open_file(&other).unwrap();
    follow_opened_files(&mut tabs, &editor);
    let followed = tabs.get(inside_tab).unwrap();
    assert_eq!(followed.root, root.path());
    assert_eq!((&followed.title, &followed.owner_plugin), (&None, &None));
    assert!(!tabs.contains(editor.active_tab_id()));
    let _ = tabs.remove(plugin_tab);
    assert_eq!(tab_roots(&tabs, "harness").count(), 0);
}

/// By default the screen is not divided, also when a plugin asks for it.
#[test]
fn a_plugin_split_is_a_tab_unless_the_user_turned_splits_on() {
    let project = tempdir().unwrap();
    std::fs::write(project.path().join("a.rs"), "a\n").unwrap();
    let mut editor = EditorState::new();
    editor.open_text("mine", None);
    editor.set_window_placement(ruvi_core::placement::WindowPlacement::default());
    let params = EditorOpenParams {
        path: "a.rs".to_owned(),
        line: None,
        col: None,
        target: OpenTarget::Split,
        focus: true,
    };
    let roots = [Root::at_real(project.path().canonicalize().unwrap())];
    for _ in 0..2 {
        handle_editor_open(&mut editor, &params, Some(project.path()), &roots).unwrap();
        assert_eq!(editor.active_tab_window_count(), 1);
        assert_eq!(editor.tab_count(), 2);
    }
}
