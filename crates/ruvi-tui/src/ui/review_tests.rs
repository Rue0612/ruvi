use std::path::PathBuf;

use ruvi_core::review::{ReviewFileSummary, ReviewLayout};

use crate::tui::FrameSerializer;
use crate::ui::responsive::COMPACT_MAX_COLS;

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
                deletes: false,
            },
            ReviewFileSummary {
                path: PathBuf::from("src/main.rs"),
                counts: (0, 1, 0),
                active: false,
                deletes: false,
            },
        ],
        active_file: 0,
        active_hunk: 1,
        active_decision: Some(HunkDecision::Pending),
        recommended: true,
        active_reason: None,
        note: Some("check the error path".to_owned()),
        list: None,
    }
}

fn bar(width: u16, rows: u16, title: &str) -> CellGrid {
    let mut grid = CellGrid::new(width, rows);
    let area = Rect {
        row: rows - 1,
        col: 0,
        width,
        height: 1,
    };
    render_review_bar(&snapshot(title), area, &mut grid, &UiTheme::default());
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
fn a_rejected_hunk_shows_its_reason_in_the_bar() {
    let snapshot = ReviewSnapshot {
        id: 1,
        title: "Turn".to_owned(),
        layout: ReviewLayout::Inline,
        files: vec![ReviewFileSummary {
            path: PathBuf::from("a.rs"),
            counts: (0, 1, 0),
            active: true,
            deletes: false,
        }],
        active_file: 0,
        active_hunk: 0,
        active_decision: Some(HunkDecision::Rejected),
        recommended: false,
        active_reason: Some("breaks the parser".to_owned()),
        note: None,
        list: None,
    };
    let mut grid = CellGrid::new(100, 1);
    let area = Rect {
        row: 0,
        col: 0,
        width: 100,
        height: 1,
    };
    render_review_bar(&snapshot, area, &mut grid, &UiTheme::default());
    let text = grid.row_text(0);
    assert!(
        text.contains("hunk 1/1 rejected: breaks the parser"),
        "{text:?}"
    );
    assert!(text.contains("inline"), "{text:?}");
    assert!(!text.contains("(recommended)"), "{text:?}");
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
        file: Some(("src/parse.rs", CodeMode::Browsing)),
        counts: (1, 0, 2),
        keys: &[("y".to_owned(), "accept")],
    };
    render_map_code_bar(bar, area, &mut grid, &UiTheme::default());
    let text = grid.row_text(0);
    assert!(
        text.starts_with(" Map: Parse the header │ src/parse.rs │ browsing │ ✓1 ✗0 ·2 │ y accept"),
        "{text:?}"
    );
    let editing = MapCodeBar {
        file: Some(("src/parse.rs", CodeMode::Editing)),
        ..bar
    };
    render_map_code_bar(editing, area, &mut grid, &UiTheme::default());
    assert!(grid.row_text(0).contains("│ editing"));
    let map = MapCodeBar {
        file: None,
        keys: &[("<CR>".to_owned(), "start")],
        ..bar
    };
    render_map_code_bar(map, area, &mut grid, &UiTheme::default());
    let text = grid.row_text(0);
    let expected = " Map: Parse the header │ ✓1 ✗0 ·2 │ <CR> start";
    assert!(text.starts_with(expected), "{text:?}");
}

fn realistic_review_snapshot() -> ReviewSnapshot {
    ReviewSnapshot {
        id: 7,
        title: "Budget review bars on narrow terminals".to_owned(),
        layout: ReviewLayout::SideBySide,
        files: vec![
            ReviewFileSummary {
                path: PathBuf::from("crates/ruvi-tui/src/ui/review.rs"),
                counts: (1, 1, 1),
                active: true,
                deletes: false,
            },
            ReviewFileSummary {
                path: PathBuf::from("crates/ruvi-tui/src/ui/responsive.rs"),
                counts: (2, 0, 0),
                active: false,
                deletes: false,
            },
        ],
        active_file: 0,
        active_hunk: 1,
        active_decision: Some(HunkDecision::Pending),
        recommended: true,
        active_reason: None,
        note: Some("verify narrow reflow".to_owned()),
        list: None,
    }
}

fn render_review_row(snapshot: &ReviewSnapshot, width: u16) -> CellGrid {
    let mut grid = CellGrid::new(width, 1);
    let area = Rect {
        row: 0,
        col: 0,
        width,
        height: 1,
    };
    render_review_bar(snapshot, area, &mut grid, &UiTheme::default());
    grid
}

fn render_map_row(bar: MapCodeBar<'_>, width: u16) -> CellGrid {
    let mut grid = CellGrid::new(width, 1);
    let area = Rect {
        row: 0,
        col: 0,
        width,
        height: 1,
    };
    render_map_code_bar(bar, area, &mut grid, &UiTheme::default());
    grid
}

#[test]
fn review_bar_preserves_status_across_40_60_80_and_120_cols() {
    let snap = realistic_review_snapshot();

    for width in [40, COMPACT_MAX_COLS, 80, 120] {
        let grid = render_review_row(&snap, width);
        let text = grid.row_text(0);
        assert!(
            text.contains("hunk 2/3 pending"),
            "width {width} dropped hunk decision: {text:?}"
        );
        assert!(
            text.contains("✓3 ✗1 ·1"),
            "width {width} dropped aggregate counts: {text:?}"
        );
        assert!(
            text.contains("(1/2)"),
            "width {width} dropped file index: {text:?}"
        );
    }

    let text_60 = render_review_row(&snap, COMPACT_MAX_COLS).row_text(0);
    assert!(
        text_60.contains("review.rs"),
        "60 cols should preserve filename via start-truncation: {text_60:?}"
    );
    assert!(
        text_60.contains(ELLIPSIS),
        "60 cols should truncate long path with ellipsis: {text_60:?}"
    );

    let text_80 = render_review_row(&snap, 80).row_text(0);
    assert!(text_80.contains("Review:"), "{text_80:?}");
    assert!(text_80.contains("review.rs"), "{text_80:?}");

    let text_120 = render_review_row(&snap, 120).row_text(0);
    assert!(text_120.contains("side by side"), "{text_120:?}");
    assert!(text_120.contains("review.rs"), "{text_120:?}");
    assert!(text_120.contains("ℹ "), "{text_120:?}");
}

#[test]
fn map_code_bar_preserves_mode_counts_and_keys_across_40_60_80_and_120_cols() {
    let keys = [("y".to_owned(), "accept"), ("n".to_owned(), "reject")];
    let bar = MapCodeBar {
        node: "Parse the header",
        file: Some(("crates/ruvi-tui/src/ui/review.rs", CodeMode::Browsing)),
        counts: (1, 0, 2),
        keys: &keys,
    };

    for width in [40, COMPACT_MAX_COLS, 80, 120] {
        let text = render_map_row(bar, width).row_text(0);
        assert!(
            text.contains("browsing"),
            "width {width} dropped mode: {text:?}"
        );
        assert!(
            text.contains("✓1 ✗0 ·2"),
            "width {width} dropped counts: {text:?}"
        );
        assert!(
            text.contains("y accept") && text.contains("n reject"),
            "width {width} dropped answer keys: {text:?}"
        );
    }

    let text_60 = render_map_row(bar, COMPACT_MAX_COLS).row_text(0);
    assert!(text_60.contains("review.rs"), "{text_60:?}");

    let text_120 = render_map_row(bar, 120).row_text(0);
    assert!(
        text_120.contains("y accept  n reject"),
        "wide bar should preserve double-space key spacing: {text_120:?}"
    );
    assert!(
        text_120.contains("crates/ruvi-tui/src/ui/review.rs"),
        "{text_120:?}"
    );
}

#[test]
fn map_code_bar_uses_key_only_fallback_below_compact_max_cols() {
    let long_keys = [("<CR>".to_owned(), "accept"), ("<BS>".to_owned(), "reject")];
    let bar = MapCodeBar {
        node: "Parse the header",
        file: Some(("crates/ruvi-tui/src/ui/review.rs", CodeMode::Browsing)),
        counts: (12, 3, 45),
        keys: &long_keys,
    };
    let text = render_map_row(bar, 40).row_text(0);
    assert!(text.contains("browsing"), "{text:?}");
    assert!(text.contains("✓12 ✗3 ·45"), "{text:?}");
    assert!(
        text.contains("<CR> <BS>"),
        "expected key-only fallback below COMPACT_MAX_COLS: {text:?}"
    );
}

#[test]
fn map_code_bar_handles_editing_empty_keys_and_no_file() {
    let empty_keys: &[(String, &str)] = &[];
    let editing = MapCodeBar {
        node: "Long walkthrough node title here",
        file: Some(("crates/ruvi-tui/src/ui/review.rs", CodeMode::Editing)),
        counts: (2, 1, 0),
        keys: &[("y".to_owned(), "accept")],
    };
    let text = render_map_row(editing, 40).row_text(0);
    assert!(text.contains("editing"), "{text:?}");
    assert!(text.contains("✓2 ✗1 ·0"), "{text:?}");
    assert!(!text.contains("y accept"), "{text:?}");

    let no_keys = MapCodeBar {
        node: "Node",
        file: None,
        counts: (0, 0, 1),
        keys: empty_keys,
    };
    let text = render_map_row(no_keys, 40).row_text(0);
    assert!(text.contains("Map: Node"), "{text:?}");
    assert!(text.contains("✓0 ✗0 ·1"), "{text:?}");
    assert!(
        !text.trim_end().ends_with('│'),
        "empty keys should not leave a trailing separator: {text:?}"
    );
}

#[test]
fn bars_handle_cjk_graphemes_and_ultra_narrow_widths_without_panicking() {
    let mut snap = realistic_review_snapshot();
    snap.title = "日本語タイトルのテスト".to_owned();
    snap.files[0].path = PathBuf::from("日本語/長いパス/review.rs");
    snap.files[0].deletes = true;

    for width in [1, 5, 10, 19, 20, 40, 60] {
        let text = render_review_row(&snap, width).row_text(0);
        assert!(display_width(text.trim_end()) <= usize::from(width));
    }

    let keys = [("y".to_owned(), "accept"), ("n".to_owned(), "reject")];
    let map = MapCodeBar {
        node: "日本語ノードの説明文",
        file: Some(("日本語/長いパス/review.rs", CodeMode::Browsing)),
        counts: (1, 0, 2),
        keys: &keys,
    };
    for width in [1, 5, 10, 19, 20, 40, 60] {
        let text = render_map_row(map, width).row_text(0);
        assert!(display_width(text.trim_end()) <= usize::from(width));
    }
}

#[test]
fn narrow_bars_remain_readable_under_no_color() {
    let snap = realistic_review_snapshot();
    let review_grid = render_review_row(&snap, 60);
    let mut no_color = FrameSerializer::with_no_color(true);
    let review_out = String::from_utf8_lossy(no_color.serialize(&review_grid)).into_owned();
    assert!(!review_out.contains("\x1b[38;"), "{review_out:?}");
    assert!(!review_out.contains("\x1b[48;"), "{review_out:?}");
    assert!(review_out.contains("hunk 2/3 "), "{review_out:?}");
    assert!(review_out.contains("pending"), "{review_out:?}");
    assert!(review_out.contains("✓3 ✗1 ·1"), "{review_out:?}");
    assert!(review_out.contains("review.rs"), "{review_out:?}");

    let keys = [("y".to_owned(), "accept"), ("n".to_owned(), "reject")];
    let map_grid = render_map_row(
        MapCodeBar {
            node: "Parse the header",
            file: Some(("crates/ruvi-tui/src/ui/review.rs", CodeMode::Browsing)),
            counts: (1, 0, 2),
            keys: &keys,
        },
        60,
    );
    let mut no_color_map = FrameSerializer::with_no_color(true);
    let map_out = String::from_utf8_lossy(no_color_map.serialize(&map_grid)).into_owned();
    assert!(!map_out.contains("\x1b[38;"), "{map_out:?}");
    assert!(!map_out.contains("\x1b[48;"), "{map_out:?}");
    assert!(map_out.contains("browsing"), "{map_out:?}");
    assert!(map_out.contains("✓1 ✗0 ·2"), "{map_out:?}");
    assert!(map_out.contains("\x1b[1my\x1b[0m accept"), "{map_out:?}");
    assert!(map_out.contains("\x1b[1mn\x1b[0m reject"), "{map_out:?}");
}

/// As in the other lines of keys.
#[test]
fn the_keys_of_the_map_bar_are_in_the_color_of_keys() {
    let keys = [("y".to_owned(), "accept")];
    let bar = MapCodeBar {
        node: "Read",
        file: None,
        counts: (0, 0, 1),
        keys: &keys,
    };
    let grid = render_map_row(bar, 80);
    let at = grid.row_text(0).chars().position(|c| c == 'y').unwrap();
    let cell = grid.get(0, u16::try_from(at).unwrap()).unwrap();
    assert_eq!(cell.fg, UiTheme::default().plugin_fg(PluginRole::Key));
}
