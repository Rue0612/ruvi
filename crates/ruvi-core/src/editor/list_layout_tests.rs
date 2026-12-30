//! Tests of the list panel's place.

use std::path::PathBuf;

use super::*;
use crate::coords::{BufferRow, CharIdx};
use crate::debug_view::DebugView;
use crate::quickfix::{DiagSeverity, QuickfixEntry};

fn with_list(entries: usize) -> EditorState {
    let mut editor = EditorState::new();
    editor.set_window_placement(WindowPlacement::default());
    let entry = QuickfixEntry {
        path: PathBuf::from("a.rs"),
        buffer_id: None,
        row: BufferRow(0),
        col: 0,
        text: "boom".to_owned(),
        severity: DiagSeverity::Error,
        code: None,
    };
    editor.quickfix_mut().set_entries(vec![entry; entries]);
    editor.sync_visible_viewports(100, 40, |_, _| 0);
    editor.open_quickfix_window(QfWindowKind::Quickfix);
    editor
}

#[test]
fn the_panel_is_under_the_windows_and_as_tall_as_its_entries() {
    let mut editor = with_list(2);
    let (rects, dividers, area) = editor.compute_tab_layout(100, 40);
    assert_eq!(dividers, [] as [crate::layout::Divider; 0]);
    let [code, panel] = rects.as_slice() else {
        panic!("two windows: {rects:?}");
    };
    assert_eq!(panel.window_id, editor.active_window_id());
    assert_eq!((panel.rect.width, panel.rect.height), (100, 8));
    // The code's statusline stays at the foot, under the panel.
    assert_eq!(code.rect.height + panel.rect.height + 1, area.height);
    assert_eq!(panel.rect.row, code.rect.row + code.rect.height);
    // Its entries get the rows between the title and the keys.
    editor.sync_visible_viewports(100, 40, |_, _| 0);
    assert_eq!(editor.active_window().viewport.1, 2);
}

#[test]
fn a_long_list_shows_at_most_its_rows_and_half_the_screen() {
    let editor = with_list(500);
    let (rects, _, area) = editor.compute_tab_layout(100, 40);
    assert_eq!(rects[1].rect.height, LIST_PANEL_ROWS + 6);
    let (rects, _, short) = editor.compute_tab_layout(100, 14);
    assert!(
        rects[1].rect.height <= short.height / 2,
        "{area:?} {rects:?}"
    );
}

#[test]
fn closing_the_code_window_takes_the_panel_with_it() {
    let mut editor = with_list(2);
    let code = editor.compute_tab_layout(100, 40).0[0].window_id;
    editor.close_panels_left_alone();
    assert_eq!(editor.active_tab_window_count(), 2, "the list is focused");
    editor.focus_window(code);
    editor.close_panels_left_alone();
    assert_eq!(editor.active_tab_window_count(), 1);
}

#[test]
fn the_screen_is_laid_out_the_same_way() {
    let editor = with_list(2);
    let (rects, _, _) = editor.compute_tab_layout(100, 40);
    let snapshot = editor.render_snapshot("NORMAL", None, None);
    assert_eq!(snapshot.dividers, [] as [crate::layout::Divider; 0]);
    let drawn: Vec<_> = snapshot.windows.iter().map(|w| w.rect).collect();
    let laid_out: Vec<_> = rects.iter().map(|w| w.rect).collect();
    assert_eq!(drawn, laid_out);
}

#[test]
fn the_panel_is_below_every_window_for_the_window_keys() {
    let mut editor = with_list(2);
    let panel = editor.active_window_id();
    let code = editor.compute_tab_layout(100, 40).0[0].window_id;
    editor.focus_window(code);
    let right = editor.split_active(SplitAxis::Vertical, true);
    let area = editor.last_layout_area();
    for from in [code, right] {
        editor.focus_window(from);
        assert_eq!(
            editor.focus_window_direction(NavDirection::Down, area),
            Some(panel)
        );
    }
}

#[test]
fn the_statusline_stays_under_the_panel() {
    let mut editor = with_list(2);
    let (_, _, area) = editor.compute_tab_layout(100, 40);
    editor.sync_visible_viewports(100, 40, |_, _| 0);
    let snapshot = editor.render_snapshot("NORMAL", None, None);
    let code = &snapshot.windows[0];
    assert_eq!(code.statusline_below, Some(area.row + area.height - 1));
    let rows = editor.window(code.window_id).map(|w| w.viewport().1);
    assert_eq!(rows, Some(code.rect.height));
}

#[test]
fn scrolloff_keeps_every_entry_of_a_short_list_on_screen() {
    let mut editor = with_list(3);
    let id = editor.active_window_id();
    let last = editor.active_buffer().rope().line_to_char(2);
    let win = editor.windows.get_mut(&id).expect("the list's window");
    win.options.scrolloff = 8;
    win.cursor = CharIdx(last);
    editor.sync_visible_viewports(100, 40, |_, _| 0);
    assert_eq!(editor.active_window().top_visual_row.0, 0);
}

#[test]
fn the_panel_fits_between_the_code_and_the_debugger() {
    let mut editor = with_list(2);
    editor.set_debug_view(Some(DebugView {
        panel: Some(Vec::new()),
        ..DebugView::default()
    }));
    editor.sync_visible_viewports(100, 40, |_, _| 0);
    let snapshot = editor.render_snapshot("NORMAL", None, None);
    let (_, areas) = snapshot.debug.as_ref().expect("the debugger shows");
    let (Some(output), Some(statusline)) = (areas.output, areas.statusline) else {
        panic!("{areas:?}");
    };
    let [code, panel] = snapshot.windows.as_slice() else {
        panic!("two windows");
    };
    assert_eq!(panel.rect.row, code.rect.row + code.rect.height);
    assert_eq!(panel.rect.row + panel.rect.height, output.row);
    assert_eq!(code.statusline_below, Some(statusline.row));
}
