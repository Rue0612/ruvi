//! Tests of [`super::SyntaxMap`].

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::buffer::Buffer;
use crate::coords::{BufferRow, ByteIdx};
use crate::editor::{BufferId, EditorState};
use crate::highlight::HighlightGroup;
use crate::treesitter::{GrammarRegistry, install_package, read_manifest};
use crate::tx::{ChangeSet, Edit, Transaction, TxOrigin};

const BUDGET: Duration = Duration::from_secs(5);

fn registry() -> (tempfile::TempDir, Arc<GrammarRegistry>) {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/grammars/json");
    let tmp = tempfile::tempdir().unwrap();
    install_package(
        tmp.path(),
        &fixture,
        None,
        &read_manifest(&fixture).unwrap(),
    )
    .unwrap();
    let registry = Arc::new(GrammarRegistry::new(Some(tmp.path().to_path_buf())));
    (tmp, registry)
}

fn editor_with(text: &str, path: &str) -> (EditorState, BufferId) {
    let mut editor = EditorState::new();
    editor.syntax_map.query_budget = BUDGET;
    let id = editor.open_text(text, Some(PathBuf::from(path)));
    editor.switch_buffer(id);
    (editor, id)
}

fn groups_on_row(editor: &EditorState, row: usize) -> Vec<(String, HighlightGroup)> {
    let snap = editor.render_snapshot("NORMAL", None, None);
    let win = &snap.windows[0];
    let line = win.rope.line(row).to_string();
    win.syntax_highlights
        .get(&BufferRow(row))
        .into_iter()
        .flatten()
        .map(|&(s, e, g)| (line[s..e].to_owned(), g))
        .collect()
}

#[test]
fn highlights_visible_buffer_and_follows_edits() {
    let (_tmp, registry) = registry();
    let (mut editor, id) = editor_with("{\"a\": 1}\n[true]\n", "/x/data.json");
    // Without a registry nothing is highlighted.
    assert!(!editor.sync_syntax(BUDGET));
    assert_eq!(groups_on_row(&editor, 0), [] as [_; 0]);

    editor.set_grammar_registry(registry);
    assert!(!editor.sync_syntax(BUDGET));
    assert_eq!(editor.buffer_language(id), Some("json"));
    let row0 = groups_on_row(&editor, 0);
    assert!(
        row0.contains(&("1".into(), HighlightGroup::Number)),
        "{row0:?}"
    );
    assert!(
        row0.contains(&("\"a\"".into(), HighlightGroup::StringSpecial)),
        "{row0:?}"
    );
    let row1 = groups_on_row(&editor, 1);
    assert!(
        row1.contains(&("true".into(), HighlightGroup::ConstantBuiltin)),
        "{row1:?}"
    );

    // Insert a number on row 1; the incremental reparse picks it up.
    let rope = editor.buffer(id).unwrap().rope().clone();
    let at = rope.line_to_byte(1) + 1;
    let tx = Transaction::new(
        ChangeSet::single(Edit::new(ByteIdx(at), ByteIdx(at), "42, "), &rope).unwrap(),
        None,
        None,
        None,
        TxOrigin::User,
    );
    editor.commit_active(tx).unwrap();
    editor.sync_syntax(BUDGET);
    let row1 = groups_on_row(&editor, 1);
    assert!(
        row1.contains(&("42".into(), HighlightGroup::Number)),
        "{row1:?}"
    );
}

#[test]
fn exposes_fold_ranges_of_visible_buffers() {
    let (_tmp, registry) = registry();
    let (mut editor, id) = editor_with("{\n  \"a\": [\n    1\n  ]\n}\n", "/x/a.json");
    assert_eq!(editor.fold_ranges(id), [] as [_; 0]);
    editor.set_grammar_registry(registry);
    editor.sync_syntax(BUDGET);
    let rows: Vec<(usize, usize)> = editor
        .fold_ranges(id)
        .iter()
        .map(|f| (f.start_row, f.end_row))
        .collect();
    assert_eq!(rows, [(0, 4), (1, 3)]);
}

fn edit_bytes(editor: &mut EditorState, id: BufferId, start: usize, end: usize, text: &str) {
    let rope = editor.buffer(id).unwrap().rope().clone();
    let tx = Transaction::new(
        ChangeSet::single(Edit::new(ByteIdx(start), ByteIdx(end), text), &rope).unwrap(),
        None,
        None,
        None,
        TxOrigin::User,
    );
    editor.commit_active(tx).unwrap();
}

#[test]
fn zc_zo_za_zm_zr_follow_fold_ranges() {
    let (_tmp, registry) = registry();
    let text = "[\n  1\n]\n{\n  \"a\": [\n    2\n  ]\n}\n\n";
    let (mut editor, _id) = editor_with(text, "/x/a.json");
    editor.set_grammar_registry(registry);
    editor.sync_syntax(BUDGET);
    let row5 = editor.active_buffer().rope().line_to_char(5);
    editor.set_cursor(crate::coords::CharIdx(row5));

    assert!(editor.fold_close(1));
    assert_eq!(editor.closed_folds(), [(4, 6)]);
    assert_eq!(editor.closed_fold_at(5), Some((4, 6)));
    let dm = editor.active_window().display_map().clone();
    assert_eq!(
        dm.closed_fold_at(BufferRow(6)),
        Some((BufferRow(4), BufferRow(6)))
    );
    let text = &dm.folds()[0].text;
    assert_eq!(
        (text.head.as_str(), text.summary.as_str()),
        ("  \"a\": ", "[...]")
    );

    // A second `zc` closes the enclosing fold; `zo` opens one level.
    assert!(editor.fold_close(1));
    assert_eq!(editor.closed_fold_at(5), Some((3, 7)));
    assert!(editor.fold_open(1));
    assert_eq!(editor.closed_folds(), [(4, 6)]);
    assert!(editor.fold_toggle(1));
    assert_eq!(editor.closed_folds(), []);
    assert!(editor.fold_toggle(1));
    assert_eq!(editor.closed_folds(), [(4, 6)]);

    editor.fold_close_all();
    assert_eq!(editor.closed_folds(), [(0, 2), (3, 7), (4, 6)]);
    editor.fold_open_all();
    assert_eq!(editor.closed_folds(), []);

    // No fold on the last line.
    let last = editor.active_buffer().rope().line_to_char(8);
    editor.set_cursor(crate::coords::CharIdx(last));
    assert!(!editor.fold_close(1));
    assert!(!editor.fold_toggle(1));
}

#[test]
fn fold_markers_and_clicks_toggle_folds() {
    let (_tmp, registry) = registry();
    let text = "[\n  1\n]\n{\n  \"a\": [\n    2\n  ]\n}\n";
    let (mut editor, _id) = editor_with(text, "/x/a.json");
    let mut opts = editor.active_window().options.clone();
    opts.foldcolumn = true;
    editor.set_window_options(opts);
    editor.set_grammar_registry(registry);
    editor.sync_syntax(BUDGET);
    let markers = |editor: &EditorState| -> Vec<(usize, bool)> {
        let snap = editor.render_snapshot("NORMAL", None, None);
        snap.windows[0]
            .fold_markers
            .iter()
            .map(|(r, &c)| (r.0, c))
            .collect()
    };
    assert_eq!(markers(&editor), [(0, false), (3, false), (4, false)]);

    // Clicking an open fold's marker closes it; inner markers hide.
    assert!(editor.toggle_fold_starting_at(3));
    assert_eq!(editor.closed_folds(), [(3, 7)]);
    assert_eq!(markers(&editor), [(0, false), (3, true)]);
    // Clicking it again opens it.
    assert!(editor.toggle_fold_starting_at(3));
    assert_eq!(editor.closed_folds(), []);
    // No fold starts on row 1.
    assert!(!editor.toggle_fold_starting_at(1));
}

#[test]
fn closed_folds_follow_edits() {
    let (_tmp, registry) = registry();
    let text = "[\n  1\n]\n{\n  \"a\": [\n    2\n  ]\n}\n";
    let (mut editor, id) = editor_with(text, "/x/a.json");
    editor.set_grammar_registry(registry);
    editor.sync_syntax(BUDGET);
    editor.fold_close_all();

    // A line inserted above every fold moves them all down.
    edit_bytes(&mut editor, id, 0, 0, "0\n");
    editor.sync_syntax(BUDGET);
    assert_eq!(editor.closed_folds(), [(1, 3), (4, 8), (5, 7)]);

    // Deleting the first fold's lines drops it and moves the rest up.
    let rope = editor.buffer(id).unwrap().rope().clone();
    edit_bytes(
        &mut editor,
        id,
        rope.line_to_byte(1),
        rope.line_to_byte(4),
        "",
    );
    editor.sync_syntax(BUDGET);
    assert_eq!(editor.closed_folds(), [(1, 5), (2, 4)]);
    let dm = editor.active_window().display_map().clone();
    assert_eq!(
        dm.closed_fold_at(BufferRow(3)),
        Some((BufferRow(1), BufferRow(5)))
    );

    // Reloading the text from disk forgets closed folds.
    editor
        .buffer_mut(id)
        .unwrap()
        .replace_from_disk(Buffer::from_text("{\n}\n"), None);
    editor.sync_syntax(BUDGET);
    assert_eq!(editor.closed_folds(), []);
}

#[test]
fn reload_reparses_from_scratch() {
    let (_tmp, registry) = registry();
    let (mut editor, id) = editor_with("[\"a\",\n2]\n", "/x/a.json");
    editor.set_grammar_registry(registry);
    editor.sync_syntax(BUDGET);
    assert!(groups_on_row(&editor, 1).contains(&("2".into(), HighlightGroup::Number)));

    // A reload replaces the text wholesale; the tree is rebuilt from scratch.
    editor
        .buffer_mut(id)
        .unwrap()
        .replace_from_disk(Buffer::from_text("[null]\n"), None);
    editor.sync_syntax(BUDGET);
    let row0 = groups_on_row(&editor, 0);
    assert!(
        row0.contains(&("null".into(), HighlightGroup::ConstantBuiltin)),
        "{row0:?}"
    );
}

#[test]
fn unknown_or_disabled_languages_stay_plain() {
    let (tmp, _registry) = registry();
    let (mut editor, id) = editor_with("{\"a\": 1}\n", "/x/notes.txt");
    let disabled = GrammarRegistry::new(Some(tmp.path().to_path_buf())).with_disabled(["json"]);
    editor.set_grammar_registry(Arc::new(GrammarRegistry::new(Some(
        tmp.path().to_path_buf(),
    ))));
    editor.sync_syntax(BUDGET);
    assert_eq!(editor.buffer_language(id), None);
    assert_eq!(groups_on_row(&editor, 0), [] as [_; 0]);

    let (mut editor, id) = editor_with("{\"a\": 1}\n", "/x/a.json");
    editor.set_grammar_registry(Arc::new(disabled));
    editor.sync_syntax(BUDGET);
    assert_eq!(editor.buffer_language(id), None);
}

#[test]
fn large_files_parse_across_several_syncs() {
    let (_tmp, registry) = registry();
    let items: Vec<String> = (0..60_000).map(|i| format!("{{\"k\": {i}}}")).collect();
    let text = format!("[\n{}\n]\n", items.join(",\n"));
    let (mut editor, _id) = editor_with(&text, "/x/big.json");
    editor.set_grammar_registry(registry);
    let mut syncs = 0;
    while editor.sync_syntax(Duration::from_millis(1)) {
        syncs += 1;
        assert!(syncs < 100_000);
    }
    assert!(syncs > 0, "a 1 ms budget should not parse this in one go");
    assert!(!editor.syntax_pending());
    assert!(groups_on_row(&editor, 1).contains(&("0".into(), HighlightGroup::Number)));
}

/// A buffer with no file, such as a review's draft, is highlighted by its
/// filetype when a grammar has that name, and not otherwise.
#[test]
fn a_buffer_with_no_file_goes_by_its_filetype() {
    let (_tmp, registry) = registry();
    let mut editor = EditorState::new();
    editor.syntax_map.query_budget = BUDGET;
    let id = editor.open_text("{\"a\": 1}\n", None);
    editor.set_grammar_registry(registry);
    assert!(!editor.sync_syntax(BUDGET));
    assert_eq!(editor.buffer_language(id), None);

    editor
        .buffer_mut(id)
        .unwrap()
        .set_filetype(Some("json".into()));
    assert!(!editor.sync_syntax(BUDGET));
    assert_eq!(editor.buffer_language(id), Some("json"));
    assert!(groups_on_row(&editor, 0).contains(&("1".into(), HighlightGroup::Number)));

    editor
        .buffer_mut(id)
        .unwrap()
        .set_filetype(Some("text".into()));
    assert!(!editor.sync_syntax(BUDGET));
    assert_eq!(editor.buffer_language(id), None);
}

#[test]
fn sync_syntax_does_not_rebuild_display_map_after_folded_edit() {
    let (_tmp, registry) = registry();
    let text = "[\n  1\n]\n{\n  \"a\": [\n    2\n  ]\n}\n";
    let (mut editor, id) = editor_with(text, "/x/a.json");
    editor.set_grammar_registry(registry);
    editor.sync_syntax(BUDGET);
    editor.fold_close_all();
    assert_eq!(editor.closed_folds(), [(0, 2), (3, 7), (4, 6)]);

    // Commit shifts folds eagerly so sync_syntax does not rebuild DisplayMap again.
    edit_bytes(&mut editor, id, 0, 0, "0\n");
    assert_eq!(editor.closed_folds(), [(1, 3), (4, 8), (5, 7)]);
    let dm_after_commit = editor.active_window().display_map().clone();
    editor.sync_syntax(BUDGET);
    assert!(
        Arc::ptr_eq(&dm_after_commit, editor.active_window().display_map()),
        "sync_syntax must not trigger a second DisplayMap rebuild after commit"
    );

    // Undo shifts folds eagerly and sync_syntax does not rebuild DisplayMap again.
    editor.undo_active().unwrap();
    assert_eq!(editor.closed_folds(), [(0, 2), (3, 7), (4, 6)]);
    let dm_after_undo = editor.active_window().display_map().clone();
    editor.sync_syntax(BUDGET);
    assert!(
        Arc::ptr_eq(&dm_after_undo, editor.active_window().display_map()),
        "sync_syntax must not trigger a second DisplayMap rebuild after undo"
    );

    // Redo shifts folds eagerly and sync_syntax does not rebuild DisplayMap again.
    editor.redo_active().unwrap();
    assert_eq!(editor.closed_folds(), [(1, 3), (4, 8), (5, 7)]);
    let dm_after_redo = editor.active_window().display_map().clone();
    editor.sync_syntax(BUDGET);
    assert!(
        Arc::ptr_eq(&dm_after_redo, editor.active_window().display_map()),
        "sync_syntax must not trigger a second DisplayMap rebuild after redo"
    );
}

#[test]
fn closed_fold_viewport_skips_hidden_rows_and_stays_fast() {
    let (_tmp, registry) = registry();
    let mut text = String::from("{\n  \"head\": [\n");
    for i in 0..5_000 {
        use std::fmt::Write as _;
        let comma = if i + 1 < 5_000 { "," } else { "" };
        let _ = writeln!(text, "    {{\"item_{i}\": {i}}}{comma}");
    }
    text.push_str("  ],\n  \"tail\": 99\n}\n");

    let (mut editor, _id) = editor_with(&text, "/x/folded.json");
    editor.set_grammar_registry(registry);
    editor.sync_visible_viewports(80, 20, |_, _| 0);
    while editor.sync_syntax(BUDGET) {}

    // Close the 5,000-line array fold on rows 1..=5002.
    editor.close_fold_range(1, 5_002);
    let started = std::time::Instant::now();
    let snap = editor.render_snapshot("NORMAL", None, None);
    let elapsed = started.elapsed();

    let highlights = &snap.windows[0].syntax_highlights;
    // Header row of the closed fold and visible rows around it are highlighted.
    assert!(highlights.contains_key(&BufferRow(1)), "fold header row 1");
    assert!(
        highlights.contains_key(&BufferRow(5_003)),
        "visible row 5003 after fold"
    );
    // Hidden interior rows inside the closed fold are skipped.
    assert!(
        !(2..=5_002).any(|r| highlights.contains_key(&BufferRow(r))),
        "hidden fold interior rows must not be queried"
    );
    assert!(
        elapsed < Duration::from_millis(100),
        "render_snapshot with 5,000-line closed fold took {elapsed:?}"
    );
}

#[test]
fn closed_fold_on_first_and_last_visible_row_highlights_headers() {
    let (_tmp, registry) = registry();
    let text = "{\n  \"first\": [\n    1,\n    2\n  ],\n  \"mid\": 3,\n  \"last\": [\n    4,\n    5\n  ]\n}\n";
    let (mut editor, _id) = editor_with(text, "/x/edges.json");
    editor.set_grammar_registry(registry);
    editor.sync_visible_viewports(80, 3, |_, _| 0);
    while editor.sync_syntax(BUDGET) {}

    editor.close_fold_range(1, 4);
    editor.close_fold_range(6, 9);
    // Scroll so visual row 1 (fold header row 1) is the first visible row and
    // visual row 3 (fold header row 6) is on the bottom edge of the 3-row view.
    editor.set_active_top_visual_row(crate::coords::VisualRow(1));
    let snap = editor.render_snapshot("NORMAL", None, None);
    let highlights = &snap.windows[0].syntax_highlights;

    assert!(highlights.contains_key(&BufferRow(1)), "first fold header");
    assert!(highlights.contains_key(&BufferRow(5)), "middle visible row");
    assert!(highlights.contains_key(&BufferRow(6)), "last fold header");
    assert!(!highlights.contains_key(&BufferRow(2)));
    assert!(!highlights.contains_key(&BufferRow(3)));
    assert!(!highlights.contains_key(&BufferRow(4)));
    assert!(!highlights.contains_key(&BufferRow(7)));
    assert!(!highlights.contains_key(&BufferRow(8)));
    assert!(!highlights.contains_key(&BufferRow(9)));
}

#[test]
fn todo_comments_reuses_shared_highlight_pass_for_context_above_viewport() {
    use crate::todo_comments::TodoKind;

    let (_tmp, registry) = registry();
    let mut text = String::from("{\n");
    for i in 0..8 {
        use std::fmt::Write as _;
        let _ = writeln!(text, "  \"k{i}\": {i},");
    }
    text.push_str("  // TODO: starts above viewport\n");
    text.push_str("  //       continues onto visible row\n");
    text.push_str("  \"done\": true\n}\n");

    let (mut editor, _id) = editor_with(&text, "/x/todos.json");
    let mut opts = editor.active_window().options.clone();
    opts.todo_comments = true;
    editor.set_window_options(opts);
    editor.set_grammar_registry(registry);
    editor.sync_visible_viewports(80, 5, |_, _| 0);
    while editor.sync_syntax(BUDGET) {}

    // Row 9 is the `// TODO:` header; scroll top_visual_row to row 10 so row 9
    // is in the 10-row context above the viewport and row 10 is visible.
    editor.set_active_top_visual_row(crate::coords::VisualRow(10));
    let snap = editor.render_snapshot("NORMAL", None, None);
    let win = &snap.windows[0];

    // Context rows above the viewport are split off from visible syntax_highlights.
    assert!(!win.syntax_highlights.contains_key(&BufferRow(9)));
    assert!(win.syntax_highlights.contains_key(&BufferRow(10)));
    // Multiline TODO continuation on row 10 is still recognized via the shared context.
    let todo = win
        .todo_comments
        .get(&BufferRow(10))
        .expect("visible continuation row should carry TodoRow");
    assert_eq!(todo.kind, TodoKind::Todo);
    assert_eq!(todo.badge, None);
}

/// A frame never waits for colors: without time left, rows stay plain.
#[test]
fn rows_past_the_query_budget_stay_plain() {
    let (_tmp, registry) = registry();
    let (mut editor, _id) = editor_with("{ \"a\": 1 }\n", "/x/plain.json");
    editor.set_grammar_registry(registry);
    editor.sync_visible_viewports(80, 3, |_, _| 0);
    while editor.sync_syntax(BUDGET) {}
    assert_ne!(groups_on_row(&editor, 0), []);
    editor.syntax_map.query_budget = Duration::ZERO;
    assert_eq!(groups_on_row(&editor, 0), []);
}
