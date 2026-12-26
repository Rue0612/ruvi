use std::path::PathBuf;

use ruvi_core::review::{ReviewFileSummary, ReviewLayout};

use super::*;

fn snapshot(title: &str) -> ReviewSnapshot {
    ReviewSnapshot {
        id: 1,
        title: title.to_owned(),
        layout: ReviewLayout::SideBySide,
        files: vec![
            ReviewFileSummary {
                path: PathBuf::from("src/lib.rs"),
                counts: (1, 0, 1),
                active: true,
            },
            ReviewFileSummary {
                path: PathBuf::from("src/main.rs"),
                counts: (0, 1, 0),
                active: false,
            },
        ],
        active_file: 0,
        active_hunk: 1,
        active_decision: Some(HunkDecision::Pending),
        recommended: true,
        active_reason: None,
        note: Some("check the error path".to_owned()),
    }
}

fn bar(width: u16, rows: u16, title: &str) -> CellGrid {
    render_bar(&snapshot(title), width, rows)
}

fn render_bar(snap: &ReviewSnapshot, width: u16, rows: u16) -> CellGrid {
    let mut grid = CellGrid::new(width, rows);
    let area = Rect {
        row: rows.saturating_sub(1),
        col: 0,
        width,
        height: u16::from(rows > 0),
    };
    render_review_bar(snap, area, &mut grid, &UiTheme::default());
    grid
}

#[test]
fn the_bar_names_the_file_the_hunk_and_the_decisions() {
    let grid = bar(120, 3, "Turn 3");
    let text = grid.row_text(2);
    for part in [
        "Review: Turn 3",
        "src/lib.rs (1/2)",
        "hunk 2/2 pending",
        "✓1 ✗1 ·1 │ side by side (recommended)",
        "ℹ check the error path",
    ] {
        assert!(text.contains(part), "{part:?} in {text:?}");
    }
    assert_eq!(grid.row_text(0).trim(), "");
}

#[test]
fn a_narrow_bar_is_cut_and_control_characters_are_not_drawn() {
    let grid = bar(20, 1, "a\u{1b}[31mb");
    let text = grid.row_text(0);
    assert!(text.trim_end().ends_with(ELLIPSIS), "{text:?}");
    assert!(!text.contains('\u{1b}'), "{text:?}");
}

#[test]
fn eighty_columns_with_long_path_keeps_filename_decision_counts_and_hint() {
    let long_path = "crates/ruvi-core/src/external_plugins/very_deep/module_name.rs";
    assert!(long_path.len() >= 60);
    let mut snap = snapshot("Refactor authentication middleware");
    snap.files[0].path = PathBuf::from(long_path);
    let grid = render_bar(&snap, 80, 1);
    let text = grid.row_text(0);

    assert!(text.contains('<'), "path should start-truncate: {text:?}");
    assert!(
        text.contains("module_name.rs"),
        "filename should remain readable: {text:?}"
    );
    assert!(
        text.contains("hunk 2/2 pending"),
        "active hunk decision should remain visible: {text:?}"
    );
    assert!(
        text.contains("✓1 ✗1 ·1"),
        "aggregate counts should remain visible: {text:?}"
    );
    assert!(
        text.contains(":h review"),
        "help hint should remain visible: {text:?}"
    );
}

#[test]
fn control_characters_are_sanitized_across_all_dynamic_fields() {
    let snap = ReviewSnapshot {
        id: 1,
        title: "Turn\u{1b}[31m 1".to_owned(),
        layout: ReviewLayout::Inline,
        files: vec![ReviewFileSummary {
            path: PathBuf::from("src/\u{7}lib.rs"),
            counts: (0, 1, 0),
            active: true,
        }],
        active_file: 0,
        active_hunk: 0,
        active_decision: Some(HunkDecision::Rejected),
        recommended: false,
        active_reason: Some("bad\u{1b}[0m change".to_owned()),
        note: Some("check\u{1b}[2J logs".to_owned()),
    };
    let grid = render_bar(&snap, 160, 1);
    let text = grid.row_text(0);
    assert!(!text.contains('\u{1b}'), "{text:?}");
    assert!(!text.contains('\u{7}'), "{text:?}");
    assert!(text.contains("hunk 1/1 rejected: bad"), "{text:?}");
    assert!(text.contains("ℹ check"), "{text:?}");
    assert!(text.contains(":h review"), "{text:?}");
}

#[test]
fn very_narrow_widths_truncate_cleanly_without_panicking() {
    let snap = snapshot("Long review title");
    for width in [0_u16, 1, 5, 10, 20, 25, 29] {
        let grid = render_bar(&snap, width, 1);
        if width > 0 {
            let text = grid.row_text(0);
            assert!(
                text.width() <= usize::from(width),
                "width {width}: {text:?}"
            );
            if width < 28 {
                assert!(
                    text.trim_end().ends_with(ELLIPSIS),
                    "width {width}: {text:?}"
                );
            } else {
                assert!(text.contains("hunk 2/2 pending"), "width {width}: {text:?}");
                assert!(text.contains("✓1 ✗1 ·1"), "width {width}: {text:?}");
            }
        }
    }
}

#[test]
fn a_rejected_hunk_shows_its_reason_in_the_bar() {
    let snap = ReviewSnapshot {
        id: 1,
        title: "Turn".to_owned(),
        layout: ReviewLayout::Inline,
        files: vec![ReviewFileSummary {
            path: PathBuf::from("a.rs"),
            counts: (0, 1, 0),
            active: true,
        }],
        active_file: 0,
        active_hunk: 0,
        active_decision: Some(HunkDecision::Rejected),
        recommended: false,
        active_reason: Some("breaks the parser".to_owned()),
        note: None,
    };
    let grid = render_bar(&snap, 100, 1);
    let text = grid.row_text(0);
    assert!(
        text.contains("hunk 1/1 rejected: breaks the parser"),
        "{text:?}"
    );
    assert!(text.contains("inline"), "{text:?}");
    assert!(!text.contains("(recommended)"), "{text:?}");
    assert!(text.contains(":h review"), "{text:?}");
}

#[test]
fn the_map_code_bar_names_the_node_the_file_and_the_mode() {
    let mut grid = CellGrid::new(80, 1);
    let area = Rect {
        row: 0,
        col: 0,
        width: 80,
        height: 1,
    };
    let bar = MapCodeBar {
        node: "Parse the header",
        path: "src/parse.rs",
        editing: false,
    };
    render_map_code_bar(bar, area, &mut grid, &UiTheme::default());
    let text = grid.row_text(0);
    assert!(
        text.starts_with(" Map: Parse the header │ src/parse.rs │ browsing"),
        "{text:?}"
    );
    let editing = MapCodeBar {
        editing: true,
        ..bar
    };
    render_map_code_bar(editing, area, &mut grid, &UiTheme::default());
    assert!(grid.row_text(0).contains("│ editing"));
}
