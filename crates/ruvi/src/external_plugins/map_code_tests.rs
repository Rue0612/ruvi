//! Tests of a code node's code in the map tab (decision 0031, 2026-12-22
//! amendment): `<CR>` shows it with the note above the first change, the
//! map keys keep moving between nodes, `<leader>htm` swaps between
//! browsing and editing, and an edit to the proposal shows at once.

use std::path::PathBuf;

use ruvi_core::coords::{BufferRow, ByteIdx};
use ruvi_core::editor::{EditorState, VirtualLineKind};
use ruvi_core::review::{ReviewFile, ReviewSession};
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};
use ruvi_modal::keymap_spec::{MAP_EDIT_FILETYPE, MAP_FILETYPE};
use ruvi_protocols::plugin::UiFlowOpenParams;
use serde_json::json;

use super::super::host_ui::PluginUi;
use super::super::map_actions::{ENTER, PREV_NODE, TOGGLE_MAP, ZOOM_OUT};
use super::CODE_BAR_ROWS;

const BEFORE: &str = "fn main() {\n    let a = 1;\n    println!(\"{a}\");\n}\n";
const AFTER: &str = "fn main() {\n    let a = 2;\n    println!(\"{a}\");\n}\n";
/// The row of the change in `AFTER`, and its indent in cells.
const CHANGED_ROW: usize = 1;
const CHANGED_INDENT: u16 = 4;

/// A review of one file in its tab, and a walkthrough in map mode whose
/// node `code` points at that file, with `code` selected.
fn walkthrough() -> (PluginUi, EditorState, u64) {
    let mut editor = EditorState::new();
    editor.open_text("mine\n", None);
    let mut ui = PluginUi::default();
    let review = ui.reviews.store.insert(ReviewSession {
        plugin: "agent".to_owned(),
        title: "Turn".to_owned(),
        files: vec![ReviewFile::from_texts(
            PathBuf::from("src/main.rs"),
            None,
            None,
            BEFORE,
            AFTER,
        )],
        ..ReviewSession::default()
    });
    ui.reviews.open_view(&mut editor, review);
    let _ = ui.sync_reviews(&mut editor);
    let params: UiFlowOpenParams = serde_json::from_value(json!({
        "title": "Walkthrough",
        "mode": "map",
        "nodes": [
            { "id": "summary", "title": "Walkthrough", "body": "One change." },
            { "id": "code", "title": "Bump a", "body": "Starts from two now.",
              "target": { "kind": "review", "review": review, "file": "src/main.rs" } },
        ],
    }))
    .unwrap();
    let flow = ui.flows.handle_open("agent", params).unwrap().0.flow.0;
    let _ = ui.sync_maps(&mut editor);
    let params = serde_json::from_value(json!({ "review": review })).unwrap();
    ui.focus_review("agent", &params, &mut editor).unwrap();
    let _ = ui.sync_maps(&mut editor);
    let tab = editor.active_tab_id();
    let (_, view) = ui.maps.view_mut(tab).unwrap();
    let session = ui.flows.session_mut(flow).unwrap();
    assert!(view.select(session, "code"));
    (ui, editor, review)
}

fn showing(editor: &EditorState) -> String {
    editor.active_buffer().rope().to_string()
}

/// `<CR>` on a code node shows the proposal of its file in place of the
/// map, read-only, with the map's keys, the cursor on the change, the bar
/// under it and the note above the change at the change's first column.
#[test]
fn enter_shows_the_code_with_its_note() {
    let (mut ui, mut editor, _) = walkthrough();
    let tab = editor.active_tab_id();
    assert_eq!(ui.map_command(ENTER, &mut editor), None);
    assert_eq!(editor.active_tab_id(), tab);
    assert!(ui.maps.code_in(tab).is_some());
    assert_eq!(showing(&editor), AFTER);
    assert!(editor.active_buffer().readonly());
    let snapshot = editor.render_snapshot("NORMAL", None, None);
    assert_eq!(snapshot.file_name.as_deref(), Some("src/main.rs"));
    assert_eq!(editor.active_key_layer(), Some(MAP_FILETYPE));
    assert_eq!(editor.cursor_row_byte_col().0, BufferRow(CHANGED_ROW));
    assert_eq!(editor.tab_dock_rows(tab), CODE_BAR_ROWS);
    let win = editor.active_window().id;
    let lines = editor.window_virtual_lines(win).unwrap();
    let before = &lines.before[&BufferRow(CHANGED_ROW)];
    let notes: Vec<_> = before
        .iter()
        .filter_map(|l| match l.kind {
            VirtualLineKind::Note { indent, title, .. } => Some((l.text.as_str(), indent, title)),
            VirtualLineKind::Deleted | VirtualLineKind::Diagnostic { .. } => None,
        })
        .collect();
    let rows = ["", "", "Bump a", "", "Starts from two now.", "", ""];
    let rows = rows.map(|text| (text, CHANGED_INDENT, text == "Bump a"));
    assert_eq!(notes, rows, "room around the note, and inside it");
    assert!(
        before
            .iter()
            .any(|l| l.kind == VirtualLineKind::Deleted && l.text.contains("let a = 1;"))
    );
}

/// While the code shows, moving to a node without code brings the map
/// back; `zo` does too.
#[test]
fn moving_off_the_code_node_or_zooming_out_shows_the_map() {
    let (mut ui, mut editor, _) = walkthrough();
    let tab = editor.active_tab_id();
    let _ = ui.map_command(ENTER, &mut editor);
    let _ = ui.map_command(PREV_NODE, &mut editor);
    assert!(ui.maps.code_in(tab).is_none());
    assert_eq!(editor.tab_dock_rows(tab), 1, "the map has its bar too");
    assert_eq!(showing(&editor), "");
    assert_eq!(editor.active_key_layer(), None);

    let flow = ui.maps.flow_in(tab).unwrap();
    let (_, view) = ui.maps.view_mut(tab).unwrap();
    assert!(view.select(ui.flows.session_mut(flow).unwrap(), "code"));
    let _ = ui.map_command(ENTER, &mut editor);
    assert!(ui.maps.code_in(tab).is_some());
    let _ = ui.map_command(ZOOM_OUT, &mut editor);
    assert!(ui.maps.code_in(tab).is_none());
    let buffers = editor.buffer_ids().count();
    let _ = ui.map_command(ENTER, &mut editor);
    let _ = ui.map_command(ZOOM_OUT, &mut editor);
    assert_eq!(editor.buffer_ids().count(), buffers, "the copy is dropped");
}

/// `<leader>htm` swaps the read-only copy for the proposal itself, with
/// Vim's keys, and back, keeping the row.
#[test]
fn toggle_map_swaps_browsing_and_editing() {
    let (mut ui, mut editor, review) = walkthrough();
    let tab = editor.active_tab_id();
    let _ = ui.map_command(ENTER, &mut editor);
    let draft = ui.reviews.draft_of(review, 0).unwrap();
    assert_eq!(ui.map_command(TOGGLE_MAP, &mut editor), None);
    assert_eq!(editor.active_tab_id(), tab);
    assert_eq!(editor.active_buffer_id(), draft);
    assert!(ui.maps.code_in(tab).unwrap().editing);
    assert_eq!(editor.active_key_layer(), Some(MAP_EDIT_FILETYPE));
    assert_eq!(editor.cursor_row_byte_col().0, BufferRow(CHANGED_ROW));
    assert_eq!(ui.map_command(TOGGLE_MAP, &mut editor), None);
    assert_ne!(editor.active_buffer_id(), draft);
    assert!(!ui.maps.code_in(tab).unwrap().editing);
    assert_eq!(editor.active_key_layer(), Some(MAP_FILETYPE));
    assert_eq!(editor.cursor_row_byte_col().0, BufferRow(CHANGED_ROW));
}

/// An edit to the proposal while editing it, or in the review's tab,
/// shows in the browsed copy.
#[test]
fn an_edit_to_the_proposal_shows_in_the_copy() {
    let (mut ui, mut editor, review) = walkthrough();
    let tab = editor.active_tab_id();
    let _ = ui.map_command(ENTER, &mut editor);
    let _ = ui.map_command(TOGGLE_MAP, &mut editor);
    type_at_start(&mut editor, "// top\n");
    let _ = ui.map_command(TOGGLE_MAP, &mut editor);
    assert!(showing(&editor).starts_with("// top\nfn main"));

    let review_tab = ui.reviews.tab_of(review).unwrap();
    let _ = editor.switch_tab(review_tab);
    let draft = ui.reviews.draft_of(review, 0).unwrap();
    assert_eq!(editor.active_buffer_id(), draft);
    type_at_start(&mut editor, "x");
    let _ = editor.switch_tab(tab);
    assert!(ui.sync_maps(&mut editor));
    assert!(showing(&editor).starts_with("x// top\n"));
    assert!(!ui.sync_maps(&mut editor), "nothing new to draw");
}

fn type_at_start(editor: &mut EditorState, text: &str) {
    let rope = editor.active_buffer().rope();
    let changes = ChangeSet::single(Edit::new(ByteIdx(0), ByteIdx(0), text), rope).unwrap();
    let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
    editor.commit_active(tx).unwrap();
}

/// In a window narrower than `textwidth`, the note wraps to fit the room
/// right of the code's first column.
#[test]
fn the_note_fits_a_narrow_window() {
    const NARROW: u16 = 24;
    const ROWS: u16 = 20;
    let (mut ui, mut editor, _) = walkthrough();
    let _ = ui.map_command(ENTER, &mut editor);
    crate::sync_viewport(&mut editor, NARROW, ROWS);
    assert!(ui.sync_maps(&mut editor));
    let cols = editor.active_window().viewport().0;
    let win = editor.active_window().id;
    let lines = editor.window_virtual_lines(win).unwrap();
    let notes: Vec<_> = lines.before[&BufferRow(CHANGED_ROW)]
        .iter()
        .filter_map(|l| match l.kind {
            VirtualLineKind::Note { indent, width, .. } => Some(indent + width),
            VirtualLineKind::Deleted | VirtualLineKind::Diagnostic { .. } => None,
        })
        .collect();
    assert!(notes.len() > 2, "the explanation wraps: {notes:?}");
    assert!(notes.iter().all(|&end| end <= cols), "{notes:?} in {cols}");
}

/// Over the code, the minimap shows in the bottom-right corner with the
/// node's place in the lesson order; `<leader>hto` switches it, and
/// `max_minimaps = 0` shows none.
#[test]
fn the_minimap_shows_over_the_code_and_switches() {
    use ruvi_core::layout::Rect;
    use ruvi_tui::ui::{CellGrid, UiTheme};

    use super::super::map_actions::TOGGLE_OVERVIEW;
    use super::super::map_minimap::{MinimapOptions, MinimapScope};
    const COLS: u16 = 90;
    const ROWS: u16 = 30;
    let (mut ui, mut editor, _) = walkthrough();
    let _ = ui.map_command(ENTER, &mut editor);
    crate::sync_viewport(&mut editor, COLS, ROWS);
    let _ = ui.sync_maps(&mut editor);
    editor.set_last_layout_area(Rect {
        row: 1,
        col: 0,
        width: COLS,
        height: ROWS,
    });
    let theme = UiTheme::default();
    let drawn = |ui: &PluginUi, editor: &EditorState| {
        let mut grid = CellGrid::new(COLS, ROWS + 2);
        ui.maps
            .render(&ui.flows, &ui.reviews, editor, &mut grid, &theme);
        (0..grid.height())
            .map(|r| grid.row_text(r))
            .collect::<Vec<_>>()
    };
    let rows = drawn(&ui, &editor);
    let header = rows.iter().position(|r| r.contains("2/2 Walkthrough"));
    let header = header.expect("minimap header");
    assert!(header > usize::from(ROWS / 2), "bottom half: {header}");
    let line = &rows[header];
    let at = line.find("2/2").unwrap();
    assert!(
        line[..at].chars().count() > usize::from(COLS / 2),
        "right half"
    );
    assert!(rows[header + 1..].iter().any(|r| r.contains("Bump a")));

    assert_eq!(ui.map_command(TOGGLE_OVERVIEW, &mut editor), None);
    assert!(
        drawn(&ui, &editor)
            .iter()
            .any(|r| r.contains("2/2 Walkthrough"))
    );

    ui.maps.set_minimap_options(MinimapOptions {
        first: MinimapScope::CurrentLevel,
        max: 0,
    });
    assert!(!drawn(&ui, &editor).iter().any(|r| r.contains("2/2")));
}
