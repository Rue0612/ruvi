#![forbid(unsafe_code)]
//! Regression tests for `FileTree` inline prompt retention, cursor-aware horizontal
//! scrolling, empty-state placeholders, bottom-bar status feedback, and two-stage `<Esc>`.

use std::fs;
use std::path::Path;
use std::sync::Arc;

#[expect(dead_code, reason = "test includes binary module via #[path]")]
#[path = "../src/features/file_tree.rs"]
mod file_tree;
#[expect(dead_code, reason = "test includes binary module via #[path]")]
#[path = "../src/plugin.rs"]
mod plugin;

use file_tree::{FileRenameHook, FileTree, FileTreeOutcome};
use ruvi_core::editor::FloatId;
use ruvi_modal::{CommandId, KeyCode, KeyModifiers, KeyPress, ModalEngine};
use ruvi_tui::ui::{CellGrid, Color, CursorShape, UiTheme, is_unsafe_control};
use tempfile::tempdir;

struct VetoRenameHook(&'static str);

impl FileRenameHook for VetoRenameHook {
    fn will_rename(&self, _old_path: &Path, _new_path: &Path) -> Result<(), String> {
        Err(self.0.to_owned())
    }

    fn did_rename(&self, _old_path: &Path, _new_path: &Path) {}
}

fn key(code: KeyCode) -> KeyPress {
    KeyPress::new(code, KeyModifiers::NONE)
}

fn type_str(tree: &mut FileTree, text: &str) {
    for ch in text.chars() {
        let _ = tree.handle_prompt_key(KeyPress::char(ch));
    }
}

fn setup_tree(root: &Path) -> (FileTree, ModalEngine) {
    let mut modal = ModalEngine::new();
    let float_id = FloatId(42);
    FileTree::register_keymaps(modal.registry_mut(), float_id);
    let mut tree = FileTree::new(root.to_path_buf(), float_id, false);
    tree.open(None);
    (tree, modal)
}

fn find_text_row(grid: &CellGrid, needle: &str) -> Option<u16> {
    (0..grid.height()).find(|&r| grid.row_text(r).contains(needle))
}

fn row_fg_for_substring(grid: &CellGrid, row: u16, needle: &str) -> Option<Color> {
    let text = grid.row_text(row);
    let byte_idx = text.find(needle)?;
    let char_idx = text[..byte_idx].chars().count();
    let mut seen = 0usize;
    for col in 0..grid.width() {
        let cell = grid.get(row, col)?;
        if cell.is_continuation {
            continue;
        }
        let g = grid.resolve_grapheme(&cell.grapheme);
        if seen == char_idx {
            return Some(cell.fg);
        }
        seen += g.chars().count();
    }
    None
}

#[test]
fn create_prompt_retains_input_and_cursor_on_error_then_recovers_on_edit() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("existing.rs"), "keep").unwrap();
    let (mut tree, modal) = setup_tree(dir.path());
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(80, 24);

    // Open create prompt, type conflicting filename, submit.
    let _ = tree.handle_popup_key(KeyPress::char('a'), modal.registry());
    type_str(&mut tree, "existing.rs");
    let outcome = tree.handle_prompt_key(key(KeyCode::Enter));
    assert!(matches!(outcome, FileTreeOutcome::Message(ref m) if m.contains("already exists")));
    assert!(tree.is_prompt_active());

    // Error message and retained input both render; error uses diagnostic_error_fg.
    tree.render_into_grid(&mut grid, &theme);
    let err_row = find_text_row(&grid, "Target already exists").expect("error row visible");
    assert_eq!(
        row_fg_for_substring(&grid, err_row, "Target"),
        Some(theme.diagnostic_error_fg)
    );
    let prompt_row = find_text_row(&grid, "Create: existing.rs").expect("prompt retained");
    assert_eq!(grid.cursor_shape(), CursorShape::Bar);
    assert_eq!(grid.cursor_pos().map(|(r, _)| r), Some(prompt_row));

    // Move cursor before `.rs`, edit input -> error clears, cursor stays in place.
    for _ in 0..3 {
        let _ = tree.handle_prompt_key(key(KeyCode::Left));
    }
    type_str(&mut tree, "_v2");
    tree.render_into_grid(&mut grid, &theme);
    assert!(find_text_row(&grid, "Target already exists").is_none());
    assert!(find_text_row(&grid, "Create: existing_v2.rs").is_some());

    // Resubmit succeeds without retyping.
    let ok = tree.handle_prompt_key(key(KeyCode::Enter));
    assert!(matches!(ok, FileTreeOutcome::Message(ref m) if m.contains("Created")));
    assert!(!tree.is_prompt_active());
    assert!(dir.path().join("existing_v2.rs").is_file());

    // Cancel via Ctrl-C after validation error closes prompt and clears error.
    let _ = tree.handle_popup_key(KeyPress::char('a'), modal.registry());
    type_str(&mut tree, "../bad.rs");
    let _ = tree.handle_prompt_key(key(KeyCode::Enter));
    assert!(tree.is_prompt_active());
    let _ = tree.handle_prompt_key(KeyPress::ctrl('c'));
    assert!(!tree.is_prompt_active());
    assert_eq!(tree.status_message(), None);
}

#[test]
fn rename_prompt_retains_input_on_validation_conflict_and_hook_veto() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("alpha.rs"), "a").unwrap();
    fs::write(dir.path().join("beta.rs"), "b").unwrap();
    let (mut tree, modal) = setup_tree(dir.path());
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(80, 24);

    // 1. Rename conflict keeps prompt open and retains typed name.
    let _ = tree.handle_popup_key(KeyPress::char('r'), modal.registry());
    let _ = tree.handle_prompt_key(KeyPress::ctrl('u'));
    type_str(&mut tree, "beta.rs");
    let conflict = tree.handle_prompt_key(key(KeyCode::Enter));
    assert!(matches!(conflict, FileTreeOutcome::Message(ref m) if m.contains("already exists")));
    assert!(tree.is_prompt_active());
    tree.render_into_grid(&mut grid, &theme);
    assert!(find_text_row(&grid, "Rename: beta.rs").is_some());
    assert!(find_text_row(&grid, "Target already exists").is_some());

    // 2. Rename validation error keeps prompt open.
    type_str(&mut tree, "/nested");
    let invalid = tree.handle_prompt_key(key(KeyCode::Enter));
    assert!(matches!(invalid, FileTreeOutcome::Message(ref m) if m.contains("single file name")));
    assert!(tree.is_prompt_active());
    let _ = tree.handle_prompt_key(key(KeyCode::Esc));
    assert!(!tree.is_prompt_active());

    // 3. Rename hook veto keeps prompt open and displays veto reason.
    tree.register_rename_hook(Arc::new(VetoRenameHook("LSP blocked rename")));
    let _ = tree.handle_popup_key(KeyPress::char('r'), modal.registry());
    let _ = tree.handle_prompt_key(KeyPress::ctrl('u'));
    type_str(&mut tree, "gamma.rs");
    let veto = tree.handle_prompt_key(key(KeyCode::Enter));
    assert_eq!(
        veto,
        FileTreeOutcome::Message("LSP blocked rename".to_owned())
    );
    assert!(tree.is_prompt_active());
    tree.render_into_grid(&mut grid, &theme);
    assert!(find_text_row(&grid, "LSP blocked rename").is_some());
    assert!(find_text_row(&grid, "Rename: gamma.rs").is_some());
}

#[test]
fn horizontal_prompt_scrolling_and_bar_cursor_in_narrow_terminal() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("main.rs"), "").unwrap();
    let (mut tree, modal) = setup_tree(dir.path());
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(40, 16);

    // Build a 100-character nested path: "seg00/seg01/.../leaf_end.rs"
    let long_path = format!(
        "{}/leaf_end.rs",
        (0..15)
            .map(|i| format!("seg{i:02}"))
            .collect::<Vec<_>>()
            .join("/")
    );
    assert!(long_path.len() >= 100);

    let _ = tree.handle_popup_key(KeyPress::char('a'), modal.registry());
    type_str(&mut tree, &long_path);
    tree.render_into_grid(&mut grid, &theme);

    let (row, col) = grid.cursor_pos().expect("bar cursor at end");
    assert_eq!(grid.cursor_shape(), CursorShape::Bar);
    let end_line = grid.row_text(row);
    assert!(
        end_line.contains("Create: …"),
        "expected leading ellipsis: {end_line:?}"
    );
    assert!(
        end_line.contains("leaf_end.rs"),
        "expected tail visible: {end_line:?}"
    );
    // Cursor sits immediately after the last visible character (inside the right border).
    let prev_cell = grid.get(row, col - 1).expect("cell before cursor");
    assert_eq!(grid.resolve_grapheme(&prev_cell.grapheme), "s");

    // Snapshot also reflects the scrolled prompt.
    let snap = tree.to_float_snapshot(40, 16);
    assert!(snap.lines.last().unwrap().contains("Create: …"));

    // Press Home -> start of path visible with trailing ellipsis, cursor on 's' of "seg00".
    let _ = tree.handle_prompt_key(key(KeyCode::Home));
    tree.render_into_grid(&mut grid, &theme);
    let (row, col) = grid.cursor_pos().expect("bar cursor at home");
    let home_line = grid.row_text(row);
    assert!(
        home_line.contains("Create: seg00"),
        "expected start visible: {home_line:?}"
    );
    assert!(
        home_line.contains("…│"),
        "expected trailing ellipsis: {home_line:?}"
    );
    let cur_cell = grid.get(row, col).expect("cell at cursor");
    assert_eq!(grid.resolve_grapheme(&cur_cell.grapheme), "s");

    // Move to middle -> both ellipses visible, insert 'X', cursor stays on visible text.
    for _ in 0..50 {
        let _ = tree.handle_prompt_key(key(KeyCode::Right));
    }
    let _ = tree.handle_prompt_key(KeyPress::char('X'));
    tree.render_into_grid(&mut grid, &theme);
    let (row, col) = grid.cursor_pos().expect("bar cursor in middle");
    let mid_line = grid.row_text(row);
    assert!(
        mid_line.contains("Create: …"),
        "expected leading ellipsis: {mid_line:?}"
    );
    assert!(
        mid_line.contains('X'),
        "expected edited char visible: {mid_line:?}"
    );
    assert!(
        mid_line.contains("…│"),
        "expected trailing ellipsis: {mid_line:?}"
    );
    let prev_cell = grid.get(row, col - 1).expect("cell before cursor");
    assert_eq!(grid.resolve_grapheme(&prev_cell.grapheme), "X");

    // Wide Unicode characters scroll cleanly with accurate Bar cursor alignment.
    let _ = tree.handle_prompt_key(KeyPress::ctrl('u'));
    type_str(&mut tree, &"🦀界".repeat(15));
    tree.render_into_grid(&mut grid, &theme);
    let (row, col) = grid.cursor_pos().expect("bar cursor after wide chars");
    assert_eq!(grid.cursor_shape(), CursorShape::Bar);
    assert!(grid.row_text(row).contains("Create: …"));
    // Cell immediately before cursor is the continuation half of '界'.
    assert!(grid.get(row, col - 1).unwrap().is_continuation);
    assert_eq!(
        grid.resolve_grapheme(&grid.get(row, col - 2).unwrap().grapheme),
        "界"
    );
}

#[test]
fn empty_directory_and_zero_match_filter_render_muted_placeholders() {
    let empty_dir = tempdir().unwrap();
    let (tree, _) = setup_tree(empty_dir.path());
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(60, 16);
    tree.render_into_grid(&mut grid, &theme);

    let empty_row = find_text_row(&grid, "  Empty directory").expect("empty placeholder rendered");
    assert_eq!(
        row_fg_for_substring(&grid, empty_row, "Empty"),
        Some(theme.gutter_fg)
    );
    let snap = tree.to_float_snapshot(60, 16);
    assert_eq!(
        snap.lines.first().map(String::as_str),
        Some("  Empty directory")
    );

    // Non-empty directory filtered to zero matches (including unsafe control char in query).
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("alpha.rs"), "").unwrap();
    let (mut tree, modal) = setup_tree(dir.path());
    let _ = tree.handle_popup_key(KeyPress::char('/'), modal.registry());
    type_str(&mut tree, "zzz\u{202E}nomatch");
    let _ = tree.handle_prompt_key(key(KeyCode::Enter));

    tree.render_into_grid(&mut grid, &theme);
    let no_match_row = find_text_row(&grid, "No matches for \"zzz<U+202E>nomatch\"")
        .expect("zero-match placeholder rendered");
    assert_eq!(
        row_fg_for_substring(&grid, no_match_row, "No matches"),
        Some(theme.gutter_fg)
    );
    for r in 0..grid.height() {
        assert!(!grid.row_text(r).chars().any(is_unsafe_control));
    }
    let snap = tree.to_float_snapshot(60, 16);
    assert!(snap.lines[0].contains("No matches for \"zzz<U+202E>nomatch\""));
}

#[test]
fn status_messages_render_in_bottom_bar_with_distinct_error_styling_and_clear_on_nav() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("alpha.rs"), "").unwrap();
    fs::write(dir.path().join("beta.rs"), "").unwrap();
    let (mut tree, modal) = setup_tree(dir.path());
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(60, 16);

    // 1. Cancel delete with `n` -> "Delete cancelled" rendered in bottom bar with info fg.
    let _ = tree.handle_popup_key(KeyPress::char('d'), modal.registry());
    let _ = tree.handle_prompt_key(KeyPress::char('n'));
    assert!(!tree.is_prompt_active());
    tree.render_into_grid(&mut grid, &theme);
    let row = find_text_row(&grid, "Delete cancelled").expect("Delete cancelled visible");
    assert_eq!(
        row_fg_for_substring(&grid, row, "Delete"),
        Some(theme.cmdline_fg)
    );
    assert!(
        tree.to_float_snapshot(60, 16)
            .lines
            .last()
            .unwrap()
            .contains("Delete cancelled")
    );

    // Navigation clears stale status message.
    let _ = tree.handle_popup_key(KeyPress::char('j'), modal.registry());
    assert_eq!(tree.status_message(), None);
    tree.render_into_grid(&mut grid, &theme);
    assert!(find_text_row(&grid, "Delete cancelled").is_none());

    // 2. Cancel delete with `<Esc>` -> also displays "Delete cancelled".
    let _ = tree.handle_popup_key(KeyPress::char('d'), modal.registry());
    let _ = tree.handle_prompt_key(key(KeyCode::Esc));
    tree.render_into_grid(&mut grid, &theme);
    assert!(find_text_row(&grid, "Delete cancelled").is_some());

    // 3. Error status (`p` with empty clipboard) renders with diagnostic_error_fg.
    let _ = tree.handle_popup_key(KeyPress::char('p'), modal.registry());
    tree.render_into_grid(&mut grid, &theme);
    let err_row = find_text_row(&grid, "Clipboard is empty").expect("error status visible");
    assert_eq!(
        row_fg_for_substring(&grid, err_row, "Clipboard"),
        Some(theme.diagnostic_error_fg)
    );
    assert_ne!(theme.diagnostic_error_fg, theme.cmdline_fg);

    // Starting a new prompt clears stale status message.
    let _ = tree.handle_popup_key(KeyPress::char('a'), modal.registry());
    assert_eq!(tree.status_message(), None);
}

#[test]
fn two_stage_esc_clears_filter_and_status_before_closing_while_q_and_backslash_close_immediately() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("alpha.rs"), "").unwrap();
    fs::write(dir.path().join("beta.rs"), "").unwrap();
    let (mut tree, modal) = setup_tree(dir.path());

    // Apply a filter and commit it.
    let _ = tree.handle_popup_key(KeyPress::char('/'), modal.registry());
    type_str(&mut tree, "alpha");
    let _ = tree.handle_prompt_key(key(KeyCode::Enter));
    assert_eq!(tree.filter_query(), "alpha");
    assert_eq!(tree.visible_paths().len(), 1);

    // Also trigger a status message ("Delete cancelled") while filtered.
    let _ = tree.handle_popup_key(KeyPress::char('d'), modal.registry());
    let _ = tree.handle_prompt_key(KeyPress::char('n'));
    assert_eq!(tree.status_message(), Some("Delete cancelled"));

    // 1st <Esc>: clears filter_query first, keeps tree open and restores full entries.
    assert_eq!(
        tree.handle_popup_key(key(KeyCode::Esc), modal.registry()),
        FileTreeOutcome::None
    );
    assert!(tree.is_open());
    assert_eq!(tree.filter_query(), "");
    assert_eq!(tree.visible_paths().len(), 2);
    assert_eq!(tree.status_message(), Some("Delete cancelled"));

    // 2nd <Esc>: clears visible status_message second, keeps tree open.
    assert_eq!(
        tree.handle_popup_key(key(KeyCode::Esc), modal.registry()),
        FileTreeOutcome::None
    );
    assert!(tree.is_open());
    assert_eq!(tree.status_message(), None);

    // 3rd <Esc>: closes the tree.
    assert_eq!(
        tree.handle_popup_key(key(KeyCode::Esc), modal.registry()),
        FileTreeOutcome::Close
    );
    assert!(!tree.is_open());

    // `q` closes immediately even while a filter is active.
    tree.open(None);
    let _ = tree.handle_command(&CommandId::new("file_tree.filter"));
    type_str(&mut tree, "beta");
    let _ = tree.handle_prompt_key(key(KeyCode::Enter));
    assert_eq!(tree.filter_query(), "beta");
    assert_eq!(
        tree.handle_popup_key(KeyPress::char('q'), modal.registry()),
        FileTreeOutcome::Close
    );
    assert!(!tree.is_open());

    // `<Bslash>` closes immediately even while a filter is active.
    tree.open(None);
    let _ = tree.handle_command(&CommandId::new("file_tree.filter"));
    let _ = tree.handle_prompt_key(KeyPress::ctrl('u'));
    type_str(&mut tree, "alpha");
    let _ = tree.handle_prompt_key(key(KeyCode::Enter));
    assert_eq!(tree.filter_query(), "alpha");
    assert_eq!(
        tree.handle_popup_key(KeyPress::char('\\'), modal.registry()),
        FileTreeOutcome::Close
    );
    assert!(!tree.is_open());
}
