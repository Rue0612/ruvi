#![forbid(unsafe_code)]
//! Wave 2A (`T2.2`) rendering tests for `ruvi-tui`:
//! multi-window splits, dividers, per-pane statuslines, multi-tab tabline + hit-testing,
//! Visual `Char`/`Line`/`Block` selection highlights, diff rendering + UTF-8 inline safety,
//! and escape/BiDi sanitization across all new surfaces.

use std::collections::BTreeMap;
use std::path::PathBuf;

use ruvi_core::coords::{BufferRow, CharIdx};
use ruvi_core::diff::DiffRowKind;
use ruvi_core::editor::{
    EditorState, TabId, TabSnapshot, VisualSelectionKind, VisualSelectionSnapshot, WindowOptions,
};
use ruvi_core::layout::{NavDirection, SplitAxis};
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};
use ruvi_tui::tui::FrameSerializer;
use ruvi_tui::ui::{
    CellGrid, CellModifiers, Color, UiTheme, gutter_width, is_unsafe_control,
    render_snapshot_to_grid, tabline_close_hit, tabline_hit_test,
};

const MALICIOUS_PAYLOAD: &str = concat!(
    "\x1b[31mCSI",
    "\x1b[2JCLEAR",
    "\x1b]0;pwned-title\x07OSC",
    "\x1bP1$q\x1b\\DCS",
    "\x00NUL\x07BEL\x08BS\x7fDEL",
    "\u{0080}C1A\u{009B}31mC1CSI\u{009D}0;x\u{009C}C1OSC\u{009F}",
    "\u{202E}RLO\u{2066}LRI\u{2069}PDI\u{061C}ALM\u{200E}LRM\u{200F}RLM",
);

#[test]
fn multi_window_splits_dividers_and_active_inactive_statuslines() {
    let mut editor = EditorState::new();
    let opts = WindowOptions {
        number: true,
        signcolumn: false,
        list: false,
        cursorline: true,
        ..WindowOptions::default()
    };
    editor.set_window_options(opts);
    editor.open_text("left top\nleft two", Some(PathBuf::from("left.rs")));

    // Create vertical split (left | right) and horizontal split inside right pane
    let _right_win = editor.split_active(SplitAxis::Vertical, true);
    editor.open_text("right top", Some(PathBuf::from("right.rs")));
    let _bottom_right_win = editor.split_active(SplitAxis::Horizontal, true);
    editor.open_text("bottom right", Some(PathBuf::from("br.rs")));

    // Make bottom-right buffer dirty
    let tx = Transaction::new(
        ChangeSet::single(
            Edit::new(
                ruvi_core::coords::ByteIdx(0),
                ruvi_core::coords::ByteIdx(0),
                "*",
            ),
            editor.active_buffer().rope(),
        )
        .unwrap(),
        Some(CharIdx(0)),
        Some(CharIdx(1)),
        None,
        TxOrigin::User,
    );
    editor.commit_active(tx).unwrap();

    let term_cols = 55;
    let term_rows = 12;
    editor.sync_visible_viewports(term_cols, term_rows, gutter_width);

    let snap = editor.render_snapshot("NORMAL", None, None);
    assert_eq!(snap.windows.len(), 3);
    assert_eq!(snap.dividers.len(), 2);

    let mut grid = CellGrid::new(term_cols, term_rows);
    let theme = UiTheme::catppuccin_mocha_transparent();
    render_snapshot_to_grid(&snap, &mut grid, &theme);

    // Vertical divider at column 27 ('│') across rows 0..11
    for r in 0..11 {
        let cell = grid.get(r, 27).unwrap();
        assert_eq!(grid.resolve_grapheme(&cell.grapheme), "│", "row {r}");
        assert_eq!(cell.fg, theme.divider_fg);
    }

    // Horizontal divider at row 5 across right pane cols 28..55 ('─')
    for c in 28..55 {
        let cell = grid.get(5, c).unwrap();
        assert_eq!(grid.resolve_grapheme(&cell.grapheme), "─", "col {c}");
        assert_eq!(cell.fg, theme.divider_fg);
    }

    // Left inactive pane statusline at row 10, cols 0..27
    let left_status: String = (0..27)
        .map(|c| grid.resolve_grapheme(&grid.get(10, c).unwrap().grapheme))
        .collect();
    assert!(left_status.starts_with(" left.rs"), "{left_status:?}");
    assert!(left_status.ends_with(" 1:1 "), "{left_status:?}");
    assert_eq!(grid.get(10, 1).unwrap().fg, theme.statusline_inactive_fg);
    assert_eq!(grid.get(10, 1).unwrap().bg, theme.statusline_inactive_bg);

    // Active bottom-right pane statusline at row 10, cols 28..55
    let active_status: String = (28..55)
        .map(|c| grid.resolve_grapheme(&grid.get(10, c).unwrap().grapheme))
        .collect();
    assert!(
        active_status.starts_with(" NORMAL  br.rs [+]"),
        "{active_status:?}"
    );
    assert_eq!(grid.get(10, 29).unwrap().fg, theme.statusline_mode_fg);
    assert_eq!(grid.get(10, 29).unwrap().bg, theme.statusline_mode_bg);

    // Terminal cursor is placed inside the active bottom-right pane (row >= 6, col >= 28)
    let (cr, cc) = grid.cursor_pos().expect("active cursor must be visible");
    assert!((6..10).contains(&cr), "cursor row {cr}");
    assert!(cc >= 28, "cursor col {cc}");

    // Navigate back to left window and verify statusline badge moves
    let area = editor.last_layout_area();
    editor.focus_window_direction(NavDirection::Left, area);
    editor.sync_visible_viewports(term_cols, term_rows, gutter_width);
    let snap2 = editor.render_snapshot("INSERT", None, None);
    render_snapshot_to_grid(&snap2, &mut grid, &theme);

    let left_status2: String = (0..27)
        .map(|c| grid.resolve_grapheme(&grid.get(10, c).unwrap().grapheme))
        .collect();
    assert!(left_status2.starts_with(" INSERT  left.rs"));
    assert_eq!(grid.get(10, 1).unwrap().bg, theme.statusline_mode_bg);
    assert_eq!(grid.get(10, 29).unwrap().bg, theme.statusline_inactive_bg);
}

#[test]
fn height_one_split_pane_renders_text_without_overlapping_statusline() {
    let mut editor = EditorState::new();
    let opts = WindowOptions {
        number: false,
        signcolumn: false,
        list: false,
        ..WindowOptions::default()
    };
    editor.set_window_options(opts);
    editor.open_text("TOP_ONLY", Some(PathBuf::from("top.rs")));
    editor.split_active(SplitAxis::Horizontal, true);
    editor.open_text("BOTTOM_ONLY", Some(PathBuf::from("bot.rs")));

    // term_rows = 4 -> content_height = 3 -> top height = 1, divider row 1, bottom height = 1, cmdline row 3
    let term_cols = 20;
    let term_rows = 4;
    editor.sync_visible_viewports(term_cols, term_rows, gutter_width);

    let snap = editor.render_snapshot("NORMAL", None, None);
    assert_eq!(snap.windows.len(), 2);
    assert_eq!(snap.windows[0].rect.height, 1);
    assert_eq!(snap.windows[1].rect.height, 1);

    let mut grid = CellGrid::new(term_cols, term_rows);
    render_snapshot_to_grid(&snap, &mut grid, &UiTheme::default());

    assert_eq!(grid.row_text(0), "TOP_ONLY");
    assert_eq!(grid.row_text(1), "────────────────────");
    assert_eq!(grid.row_text(2), "BOTTOM_ONLY");
}

#[test]
fn multi_tab_tabline_rendering_and_hit_test_consistency() {
    let mut editor = EditorState::new();
    editor.open_text("first tab", Some(PathBuf::from("alpha.rs")));

    // Single tab -> no tabline row (row 0 is buffer text)
    editor.sync_visible_viewports(40, 8, gutter_width);
    let snap_single = editor.render_snapshot("NORMAL", None, None);
    assert_eq!(snap_single.tabs.len(), 1);
    let mut grid = CellGrid::new(40, 8);
    let theme = UiTheme::catppuccin_mocha_transparent();
    render_snapshot_to_grid(&snap_single, &mut grid, &theme);
    assert!(grid.row_text(0).contains("first tab"));

    // Add second and third tabs (second tab has wide CJK label & is dirty)
    let _tab2 = editor.new_tab();
    editor.open_text("second", Some(PathBuf::from("日本語.rs")));
    let tx = Transaction::new(
        ChangeSet::single(
            Edit::new(
                ruvi_core::coords::ByteIdx(0),
                ruvi_core::coords::ByteIdx(0),
                "!",
            ),
            editor.active_buffer().rope(),
        )
        .unwrap(),
        Some(CharIdx(0)),
        Some(CharIdx(1)),
        None,
        TxOrigin::User,
    );
    editor.commit_active(tx).unwrap();

    let _tab3 = editor.new_tab();
    editor.open_text("third", Some(PathBuf::from("gamma.rs")));
    editor.prev_tab(); // focus tab2

    editor.sync_visible_viewports(50, 8, gutter_width);
    let snap_multi = editor.render_snapshot("NORMAL", None, None);
    assert_eq!(snap_multi.tabs.len(), 3);

    let mut grid = CellGrid::new(50, 8);
    render_snapshot_to_grid(&snap_multi, &mut grid, &theme);

    // Neovim's built-in tabline: ` [count][+] label ` per tab, `X` (close) in the last column.
    let tabline = grid.row_text(0);
    assert_eq!(
        tabline,
        " alpha.rs  + 日本語.rs  gamma.rs                 X"
    );

    // Inactive tabs use TabLine colors, the fill after the tabs stays transparent.
    assert_eq!(grid.get(0, 1).unwrap().bg, theme.tabline_bg);
    assert_eq!(grid.get(0, 1).unwrap().fg, theme.tabline_fg);
    assert_eq!(grid.get(0, 40).unwrap().bg, Color::Reset);
    assert_eq!(grid.get(0, 49).unwrap().fg, theme.tabline_fg);

    // Tab 1: " alpha.rs " -> cols 0..10
    // Tab 2: " + 日本語.rs " -> cols 10..23 (1 + 1 + 1 + 9 + 1 = 13 cols)
    // Tab 3: " gamma.rs " -> cols 23..33
    assert_eq!(grid.get(0, 11).unwrap().bg, theme.tabline_active_bg);
    assert_eq!(grid.get(0, 11).unwrap().fg, theme.tabline_active_fg);

    // Hit-test must match every single column of each tab span
    for c in 0..10 {
        assert_eq!(
            tabline_hit_test(&snap_multi.tabs, 50, c, 0),
            Some(snap_multi.tabs[0].id),
            "col {c}"
        );
    }
    for c in 10..23 {
        assert_eq!(
            tabline_hit_test(&snap_multi.tabs, 50, c, 0),
            Some(snap_multi.tabs[1].id),
            "col {c}"
        );
    }
    for c in 23..33 {
        assert_eq!(
            tabline_hit_test(&snap_multi.tabs, 50, c, 0),
            Some(snap_multi.tabs[2].id),
            "col {c}"
        );
    }
    for c in 33..50 {
        assert_eq!(
            tabline_hit_test(&snap_multi.tabs, 50, c, 0),
            None,
            "col {c}"
        );
    }
    assert!(tabline_close_hit(&snap_multi.tabs, 50, 49, 0));
    assert!(!tabline_close_hit(&snap_multi.tabs, 50, 48, 0));
    assert!(!tabline_close_hit(&snap_single.tabs, 50, 49, 0));
    assert_eq!(tabline_hit_test(&snap_multi.tabs, 50, 12, 1), None);

    // Overflow / narrow terminal truncation consistency
    let narrow_tabs = vec![
        TabSnapshot {
            id: TabId(1),
            label: "abcdef".to_owned(),
            active: true,
            dirty: false,
            window_count: 1,
        },
        TabSnapshot {
            id: TabId(2),
            label: "xyz".to_owned(),
            active: false,
            dirty: true,
            window_count: 1,
        },
    ];
    // Width 10: tab width 6 (minimum), labels cut from their start; the loop stops 4 columns early.
    assert_eq!(tabline_hit_test(&narrow_tabs, 10, 0, 0), Some(TabId(1)));
    assert_eq!(tabline_hit_test(&narrow_tabs, 10, 5, 0), Some(TabId(1)));
    assert_eq!(tabline_hit_test(&narrow_tabs, 10, 6, 0), None);
    assert!(tabline_close_hit(&narrow_tabs, 10, 9, 0));
}

#[test]
fn visual_char_line_block_selection_highlights_active_pane_only() {
    let mut editor = EditorState::new();
    let opts = WindowOptions {
        number: false,
        signcolumn: false,
        list: false,
        tabstop: 4,
        cursorline: true,
        ..WindowOptions::default()
    };
    editor.set_window_options(opts);
    editor.open_text("abcd\n\tef\n1234", Some(PathBuf::from("vis.txt")));
    editor.split_active(SplitAxis::Vertical, true);
    editor.open_text("other\npane", Some(PathBuf::from("other.txt")));

    // Focus back to left pane
    let area = ruvi_core::layout::Rect {
        row: 0,
        col: 0,
        width: 30,
        height: 8,
    };
    editor.focus_window_direction(NavDirection::Left, area);
    editor.sync_visible_viewports(30, 8, gutter_width);

    let theme = UiTheme::catppuccin_mocha_transparent();
    let mut grid = CellGrid::new(30, 8);

    // 1. Visual Char (reverse anchor/cursor: line 1 'e' -> line 0 'c')
    // "abcd\n\tef\n1234": line0 chars 0..4, '\n' char 4, line1 '\t' char 5, 'e' char 6
    editor.set_visual_selection(Some(VisualSelectionSnapshot {
        kind: VisualSelectionKind::Char,
        anchor: CharIdx(6),
        cursor: CharIdx(2),
        block_want_eol: false,
    }));
    let snap_char = editor.render_snapshot("VISUAL", None, None);
    render_snapshot_to_grid(&snap_char, &mut grid, &theme);

    assert_ne!(grid.get(0, 1).unwrap().bg, theme.visual_bg); // 'b'
    assert_eq!(grid.get(0, 2).unwrap().bg, theme.visual_bg); // 'c'
    assert_eq!(grid.get(0, 3).unwrap().bg, theme.visual_bg); // 'd'
    assert_eq!(grid.get(1, 0).unwrap().bg, theme.visual_bg); // tab col 0
    assert_eq!(grid.get(1, 3).unwrap().bg, theme.visual_bg); // tab col 3
    assert_eq!(grid.get(1, 4).unwrap().bg, theme.visual_bg); // 'e'
    assert_ne!(grid.get(1, 5).unwrap().bg, theme.visual_bg); // 'f'
    // Inactive right pane must NOT get visual_bg
    for c in 15..30 {
        assert_ne!(grid.get(0, c).unwrap().bg, theme.visual_bg);
        assert_ne!(grid.get(1, c).unwrap().bg, theme.visual_bg);
    }

    // 2. Visual Line across rows 0..=1
    editor.set_visual_selection(Some(VisualSelectionSnapshot {
        kind: VisualSelectionKind::Line,
        anchor: CharIdx(0),
        cursor: CharIdx(6),
        block_want_eol: false,
    }));
    let snap_line = editor.render_snapshot("V-LINE", None, None);
    render_snapshot_to_grid(&snap_line, &mut grid, &theme);
    for c in 0..=4 {
        assert_eq!(grid.get(0, c).unwrap().bg, theme.visual_bg, "row0 col {c}");
    }
    for c in 0..=6 {
        assert_eq!(grid.get(1, c).unwrap().bg, theme.visual_bg, "row1 col {c}");
    }
    assert_ne!(grid.get(2, 0).unwrap().bg, theme.visual_bg);

    // 3. Visual Block (<C-v>) across rows 0..=2, display cols 1..=2
    // Row 0 ("abcd"): 'b' (dcol 1), 'c' (dcol 2)
    // Row 1 ("\tef"): tab cols 1 & 2
    // Row 2 ("1234"): '2' (dcol 1), '3' (dcol 2)
    editor.set_visual_selection(Some(VisualSelectionSnapshot {
        kind: VisualSelectionKind::Block,
        anchor: CharIdx(1),  // row 0, 'b' (dcol 1)
        cursor: CharIdx(11), // row 2, '3' (dcol 2)
        block_want_eol: false,
    }));
    let snap_block = editor.render_snapshot("V-BLOCK", None, None);
    render_snapshot_to_grid(&snap_block, &mut grid, &theme);

    for r in 0..=2 {
        assert_ne!(grid.get(r, 0).unwrap().bg, theme.visual_bg, "r{r} c0");
        assert_eq!(grid.get(r, 1).unwrap().bg, theme.visual_bg, "r{r} c1");
        assert_eq!(grid.get(r, 2).unwrap().bg, theme.visual_bg, "r{r} c2");
        assert_ne!(grid.get(r, 3).unwrap().bg, theme.visual_bg, "r{r} c3");
    }

    // 4. Visual Block with block_want_eol = true extends to EOL of every row in range
    editor.set_visual_selection(Some(VisualSelectionSnapshot {
        kind: VisualSelectionKind::Block,
        anchor: CharIdx(2), // row 0, dcol 2
        cursor: CharIdx(10),
        block_want_eol: true,
    }));
    let snap_block_eol = editor.render_snapshot("V-BLOCK", None, None);
    render_snapshot_to_grid(&snap_block_eol, &mut grid, &theme);
    assert_eq!(grid.get(0, 2).unwrap().bg, theme.visual_bg); // 'c'
    assert_eq!(grid.get(0, 3).unwrap().bg, theme.visual_bg); // 'd'
    assert_eq!(grid.get(1, 5).unwrap().bg, theme.visual_bg); // 'f'
    assert_eq!(grid.get(2, 3).unwrap().bg, theme.visual_bg); // '4'
}

#[test]
fn diff_highlights_filler_rows_inline_utf8_clamping_and_cursor_offset() {
    let mut editor = EditorState::new();
    let opts = WindowOptions {
        number: true,
        signcolumn: false,
        list: false,
        cursorline: false,
        ..WindowOptions::default()
    };
    editor.set_window_options(opts);
    let left_win = editor.active_window_id();
    editor.open_text(
        "same\ndeleted line\nend\ncafé",
        Some(PathBuf::from("old.txt")),
    );

    let right_win = editor.split_active(SplitAxis::Vertical, true);
    editor.open_text("same\nend\ncafé+", Some(PathBuf::from("new.txt")));
    editor.enable_diff_pair(left_win, right_win);

    // Move cursor in right_win onto row 1 ("end") which sits below 1 filler row
    let row1_char = CharIdx(editor.active_buffer().rope().line_to_char(1));
    editor.set_cursor(row1_char);

    let term_cols = 41;
    let term_rows = 8;
    editor.sync_visible_viewports(term_cols, term_rows, gutter_width);

    let mut snap = editor.render_snapshot("NORMAL", None, None);
    assert_eq!(snap.windows.len(), 2);

    // Inject malformed / mid-UTF-8 / out-of-bounds inline ranges onto right pane row 2 ("café+")
    let mut bad_inline = BTreeMap::new();
    bad_inline.insert(BufferRow(2), vec![(4, 999), (5, 2)]); // byte 4 is inside 'é' (3..5)
    snap.windows[1].diff_inline = bad_inline;
    snap.windows[1]
        .diff_highlights
        .insert(BufferRow(2), DiffRowKind::Modified);

    let mut grid = CellGrid::new(term_cols, term_rows);
    let theme = UiTheme::catppuccin_mocha_transparent();
    render_snapshot_to_grid(&snap, &mut grid, &theme);

    let left_gutter = gutter_width(4, &snap.windows[0].options);
    let right_pane_col = snap.windows[1].rect.col;
    let right_gutter = gutter_width(3, &snap.windows[1].options);

    // Left pane row 1 ("deleted line") gets diff_delete_bg
    assert_eq!(grid.get(1, left_gutter).unwrap().bg, theme.diff_delete_bg);

    // Right pane row 1 is a virtual filler row ('-' with diff_delete_bg)
    assert_eq!(
        grid.resolve_grapheme(&grid.get(1, right_pane_col + right_gutter).unwrap().grapheme),
        "-"
    );
    assert_eq!(
        grid.get(1, right_pane_col + right_gutter).unwrap().bg,
        theme.diff_delete_bg
    );

    // Right pane row 3 is buffer row 2 ("café+"): "caf" gets diff_change_bg, "é+" gets diff_text_bg
    assert_eq!(
        grid.get(3, right_pane_col + right_gutter).unwrap().bg,
        theme.diff_change_bg
    );
    assert_eq!(
        grid.get(3, right_pane_col + right_gutter + 3).unwrap().bg,
        theme.diff_text_bg
    );
    assert_eq!(
        grid.get(3, right_pane_col + right_gutter + 4).unwrap().bg,
        theme.diff_text_bg
    );

    // Cursor in right pane ("end" at buffer row 1) MUST be on screen row 2 (after the 1 filler row), not row 1!
    assert_eq!(grid.cursor_pos(), Some((2, right_pane_col + right_gutter)));
}

#[test]
fn sanitization_across_tabline_splits_and_diff_panes() {
    let mut editor = EditorState::new();
    let opts = WindowOptions {
        list: false,
        ..WindowOptions::default()
    };
    editor.set_window_options(opts);
    let left_win = editor.active_window_id();
    editor.open_text(
        &format!("left {MALICIOUS_PAYLOAD}"),
        Some(PathBuf::from(format!("tab1_{MALICIOUS_PAYLOAD}.rs"))),
    );

    let right_win = editor.split_active(SplitAxis::Vertical, true);
    editor.open_text(
        &format!("right {MALICIOUS_PAYLOAD}"),
        Some(PathBuf::from(format!("split2_{MALICIOUS_PAYLOAD}.rs"))),
    );
    editor.enable_diff_pair(left_win, right_win);

    let _tab2 = editor.new_tab();
    editor.open_text(
        "tab2",
        Some(PathBuf::from(format!("tab2_{MALICIOUS_PAYLOAD}.rs"))),
    );
    editor.prev_tab();

    editor.sync_visible_viewports(80, 12, gutter_width);
    let snap = editor.render_snapshot(&format!("NORMAL{MALICIOUS_PAYLOAD}"), None, None);

    let mut grid = CellGrid::new(80, 12);
    render_snapshot_to_grid(&snap, &mut grid, &UiTheme::default());

    for (idx, cell) in grid.cells().iter().enumerate() {
        let g = grid.resolve_grapheme(&cell.grapheme);
        assert!(
            !g.chars().any(is_unsafe_control),
            "unsafe control char leaked at cell {idx}: {g:?}"
        );
    }

    let mut serializer = FrameSerializer::new();
    let bytes = serializer.serialize(&grid);
    let text = std::str::from_utf8(bytes).unwrap();
    assert!(!text.contains("\x1b[31m"));
    assert!(!text.contains("\x1b[2J"));
    assert!(!text.contains("\x1b]0;"));
    assert!(!text.contains("\x1bP"));
    assert!(!text.contains('\x07'));
    assert!(!text.contains('\x7f'));
}

#[test]
fn syntax_highlights_color_text_and_yield_to_visual_selection() {
    use ruvi_core::highlight::HighlightGroup;

    let mut editor = EditorState::new();
    editor.set_window_options(WindowOptions {
        number: false,
        signcolumn: false,
        list: false,
        cursorline: false,
        ..WindowOptions::default()
    });
    editor.open_text("fn main() // hi\n", Some(PathBuf::from("a.rs")));
    let theme = UiTheme::default();
    let keyword = theme.syntax.get(HighlightGroup::Keyword).unwrap();
    let comment = theme.syntax.get(HighlightGroup::Comment).unwrap();

    let mut snap = editor.render_snapshot("NORMAL", None, None);
    snap.windows[0].syntax_highlights.insert(
        BufferRow(0),
        vec![
            (0, 2, HighlightGroup::Keyword),
            (10, 15, HighlightGroup::Comment),
            (3, 7, HighlightGroup::Variable), // no style in the theme: default color
        ],
    );
    // Spans must be sorted; the renderer relies on it.
    snap.windows[0]
        .syntax_highlights
        .get_mut(&BufferRow(0))
        .unwrap()
        .sort_unstable_by_key(|s| s.0);
    let mut grid = CellGrid::new(30, 5);
    render_snapshot_to_grid(&snap, &mut grid, &theme);

    let cell = |col| grid.get(0, col).unwrap().clone();
    assert_eq!(cell(0).fg, keyword.fg.unwrap());
    assert_eq!(cell(1).fg, keyword.fg.unwrap());
    assert_eq!(
        cell(3).fg,
        theme.fg,
        "group without a style keeps the text color"
    );
    assert_eq!(cell(10).fg, comment.fg.unwrap());
    assert!(cell(10).modifiers.contains(CellModifiers::ITALIC));
    assert_eq!(cell(2).fg, theme.fg, "unhighlighted space");

    // Visual selection keeps the syntax foreground but paints the selection bg.
    snap.visual_selection = Some(VisualSelectionSnapshot {
        kind: VisualSelectionKind::Char,
        anchor: CharIdx(0),
        cursor: CharIdx(1),
        block_want_eol: false,
    });
    let mut grid = CellGrid::new(30, 5);
    render_snapshot_to_grid(&snap, &mut grid, &theme);
    let selected = grid.get(0, 0).unwrap();
    assert_eq!(selected.fg, keyword.fg.unwrap());
    assert_eq!(selected.bg, theme.visual_bg);
}

#[test]
fn closed_fold_renders_as_rues_foldtext_with_marker() {
    use ruvi_core::highlight::HighlightGroup;

    let mut editor = EditorState::new();
    editor.set_window_options(WindowOptions {
        signcolumn: false,
        list: false,
        cursorline: false,
        relativenumber: false,
        number: true,
        foldcolumn: true,
        ..WindowOptions::default()
    });
    editor.open_text("a\n  fn b() {\n    c\n  }\nd\n", None);
    editor.close_fold_range(1, 3);
    let theme = UiTheme::default();
    let keyword = theme.syntax.get(HighlightGroup::Keyword).unwrap();
    let comment = theme.syntax.get(HighlightGroup::Comment).unwrap();
    let mut snap = editor.render_snapshot("NORMAL", None, None);
    // `fn` keyword on the fold's first line.
    snap.windows[0]
        .syntax_highlights
        .insert(BufferRow(1), vec![(2, 4, HighlightGroup::Keyword)]);
    assert_eq!(
        snap.windows[0].fold_markers.get(&BufferRow(1)),
        Some(&true),
        "closed fold marker"
    );
    let mut grid = CellGrid::new(30, 6);
    render_snapshot_to_grid(&snap, &mut grid, &theme);

    // Line numbers, then the fold marker (like snacks.nvim's statuscolumn).
    assert_eq!(grid.row_text(0).trim_end(), "  1   a");
    assert_eq!(grid.row_text(1).trim_end(), "  2 \u{25b8}   fn b() {...}");
    assert_eq!(grid.row_text(2).trim_end(), "  5   d");
    let cell = |col| grid.get(1, col).unwrap().clone();
    assert_eq!(cell(4).fg, theme.foldcolumn_fg);
    assert_eq!(cell(8).fg, keyword.fg.unwrap(), "syntax color kept");
    assert_eq!(cell(11).fg, theme.folded_fg, "plain text in Folded");
    assert_eq!(cell(15).fg, comment.fg.unwrap(), "summary in Comment");
    assert_eq!(cell(15).modifiers, comment.modifiers);
    assert_eq!(
        grid.resolve_grapheme(&cell(29).grapheme),
        " ",
        "blank filler"
    );
}

#[test]
fn statuscolumn_shows_marks_then_numbers_then_fold_markers() {
    let mut editor = EditorState::new();
    editor.set_window_options(WindowOptions {
        signcolumn: true,
        list: false,
        cursorline: false,
        number: true,
        foldcolumn: true,
        mark_signs: true,
        fold_open_markers: false,
        ..WindowOptions::default()
    });
    editor.open_text("a\n  b {\n    c\n  }\nd\n", None);
    assert!(editor.set_mark('q'));
    editor.set_cursor(CharIdx(18)); // row 4 ("d")
    assert!(editor.set_mark('B'));
    editor.close_fold_range(1, 3);
    let snap = editor.render_snapshot("NORMAL", None, None);
    let mut grid = CellGrid::new(30, 6);
    let theme = UiTheme::default();
    render_snapshot_to_grid(&snap, &mut grid, &theme);

    // [mark sign 2][number 4][fold marker 2][text]
    assert_eq!(grid.row_text(0).trim_end(), "q   1   a");
    assert_eq!(grid.row_text(1).trim_end(), "    2 \u{25b8}   b {...}");
    assert_eq!(grid.row_text(2).trim_end(), "B   5   d");
    assert_eq!(grid.get(0, 0).unwrap().fg, theme.mark_sign_fg);
    assert_eq!(grid.get(1, 6).unwrap().fg, theme.foldcolumn_fg);

    // Marks stay hidden unless `mark_signs` is on.
    let mut opts = editor.active_window().options.clone();
    opts.mark_signs = false;
    editor.set_window_options(opts);
    let snap = editor.render_snapshot("NORMAL", None, None);
    assert!(snap.windows[0].mark_signs.is_empty());
}

#[test]
fn yanked_text_flashes_with_the_yank_colors() {
    let mut editor = EditorState::new();
    editor.open_text("foo bar\n", None);
    editor.set_yank_highlight(Some(std::time::Duration::from_millis(150)));
    editor.sync_visible_viewports(30, 6, gutter_width);
    editor.flash_yank_chars(CharIdx(4), CharIdx(7));
    let snap = editor.render_snapshot("NORMAL", None, None);
    let mut grid = CellGrid::new(30, 6);
    let theme = UiTheme::catppuccin_mocha_transparent();
    render_snapshot_to_grid(&snap, &mut grid, &theme);
    let row: Vec<_> = (0..30).map(|c| grid.get(0, c).unwrap().clone()).collect();
    let start = row
        .iter()
        .position(|c| grid.resolve_grapheme(&c.grapheme) == "b")
        .expect("bar on screen");
    for cell in &row[start..start + 3] {
        assert_eq!((cell.fg, cell.bg), (theme.yank_fg, theme.yank_bg));
    }
    assert_ne!(row[start - 2].bg, theme.yank_bg);
}

#[test]
fn indent_guides_draw_on_levels_and_blank_lines() {
    let mut editor = EditorState::new();
    editor.open_text("fn a() {\n    if x {\n        y();\n\n    }\n}\n", None);
    let id = editor.active_buffer_id();
    editor
        .buffer_mut(id)
        .expect("buffer")
        .set_filetype(Some("rust".into()));
    let mut opts = editor.active_window().options.clone();
    opts.indent_guides = true;
    opts.number = false;
    opts.signcolumn = false;
    opts.foldcolumn = false;
    editor.set_window_options(opts);
    editor.sync_visible_viewports(30, 8, gutter_width);
    let snap = editor.render_snapshot("NORMAL", None, None);
    let mut grid = CellGrid::new(30, 8);
    let theme = UiTheme::catppuccin_mocha_transparent();
    render_snapshot_to_grid(&snap, &mut grid, &theme);
    let rows: Vec<String> = (0..6)
        .map(|r| grid.row_text(r).trim_end().to_owned())
        .collect();
    assert_eq!(
        rows,
        [
            "fn a() {",
            "▎   if x {",
            "▎   ▎   y();",
            "▎   ▎",
            "▎   }",
            "}"
        ]
    );
    assert_eq!(grid.get(1, 0).unwrap().fg, theme.indent_guide_fg);
}

#[test]
fn indent_scope_draws_its_guide_and_underlines_in_the_scope_color() {
    use ruvi_core::indent_guides::{GuideCell, GuideColor, GuideRow};
    let mut editor = EditorState::new();
    editor.open_text("ab {\n    x\n}\n", None);
    let mut opts = editor.active_window().options.clone();
    opts.number = false;
    opts.signcolumn = false;
    opts.foldcolumn = false;
    editor.set_window_options(opts);
    editor.sync_visible_viewports(30, 6, gutter_width);
    let mut snap = editor.render_snapshot("NORMAL", None, None);
    let guides = &mut snap.windows[0].indent_guides;
    guides.insert(
        BufferRow(0),
        GuideRow {
            cells: Vec::new(),
            underlines: vec![(0, 4)],
        },
    );
    let scope_cell = GuideCell {
        ch: '\u{258e}',
        color: GuideColor::Scope,
        underline: false,
    };
    guides.insert(
        BufferRow(1),
        GuideRow {
            cells: vec![scope_cell],
            underlines: Vec::new(),
        },
    );
    let mut grid = CellGrid::new(30, 6);
    let theme = UiTheme::catppuccin_mocha_transparent();
    render_snapshot_to_grid(&snap, &mut grid, &theme);
    for col in 0..4 {
        let cell = grid.get(0, col).unwrap();
        assert!(cell.modifiers.contains(CellModifiers::UNDERLINE));
        assert_eq!(cell.underline_color, Some(theme.indent_scope_fg));
    }
    assert!(
        !grid
            .get(0, 4)
            .unwrap()
            .modifiers
            .contains(CellModifiers::UNDERLINE)
    );
    assert_eq!(grid.row_text(1).trim_end(), "\u{258e}   x");
    assert_eq!(grid.get(1, 0).unwrap().fg, theme.indent_scope_fg);
}

#[test]
fn todo_comments_draw_badge_text_and_continuation() {
    use ruvi_core::todo_comments::{TodoKind, TodoRow};
    let mut editor = EditorState::new();
    editor.open_text("-- TODO: first\n--       more\nlet x = 1;\n", None);
    let mut opts = editor.active_window().options.clone();
    opts.number = false;
    opts.signcolumn = false;
    opts.foldcolumn = false;
    editor.set_window_options(opts);
    editor.sync_visible_viewports(30, 8, gutter_width);
    let mut snap = editor.render_snapshot("NORMAL", None, None);
    snap.windows[0].todo_comments.insert(
        BufferRow(0),
        TodoRow {
            kind: TodoKind::Todo,
            badge: Some((2, 8)),
            text: (7, 14),
        },
    );
    snap.windows[0].todo_comments.insert(
        BufferRow(1),
        TodoRow {
            kind: TodoKind::Todo,
            badge: None,
            text: (3, 14),
        },
    );
    let mut grid = CellGrid::new(30, 8);
    let theme = UiTheme::catppuccin_mocha_transparent();
    render_snapshot_to_grid(&snap, &mut grid, &theme);
    // Badge: the cell before the keyword, the keyword and the colon.
    for col in 2..7 {
        let c = grid.get(0, col).unwrap();
        assert_eq!(
            (c.fg, c.bg),
            (theme.todo_keyword_fg, theme.todo_todo_fg),
            "col {col}"
        );
    }
    // The colon cell shows the keyword color on itself; the text after it is
    // colored without a background.
    let colon = grid.get(0, 7).unwrap();
    assert_eq!(
        (colon.fg, colon.bg),
        (theme.todo_todo_fg, theme.todo_todo_fg)
    );
    let text = grid.get(0, 9).unwrap();
    assert_eq!(text.fg, theme.todo_todo_fg);
    assert_ne!(text.bg, theme.todo_todo_fg);
    // Continuation lines only color the text from the keyword column.
    assert_ne!(grid.get(1, 2).unwrap().fg, theme.todo_todo_fg);
    assert_eq!(grid.get(1, 5).unwrap().fg, theme.todo_todo_fg);
    // Rows without a todo keep their colors.
    assert_ne!(grid.get(2, 0).unwrap().fg, theme.todo_todo_fg);
}

#[test]
fn diagnostics_draw_signs_undercurls_and_end_of_line_messages() {
    use ruvi_core::diagnostics::{Diagnostic, DiagnosticSeverity};
    use ruvi_core::tx::BufferVersion;

    let mut editor = EditorState::new();
    editor.set_window_options(WindowOptions {
        signcolumn: true,
        list: false,
        cursorline: false,
        number: true,
        mark_signs: true,
        ..WindowOptions::default()
    });
    let id = editor.open_text("let x = 1;\nlet y = 2;\n", None);
    assert!(editor.set_mark('q')); // row 0: shares the sign column with `E`
    let diag = |range, severity, message: &str| Diagnostic {
        range,
        severity,
        message: message.to_owned(),
        source: None,
        code: None,
        server: "ls".to_owned(),
    };
    let base = BufferVersion::default();
    assert!(editor.publish_diagnostics(
        id,
        "ls",
        base,
        vec![
            diag(4..5, DiagnosticSeverity::Error, "unused `x`\nlonger detail"),
            diag(15..16, DiagnosticSeverity::Hint, "hint here"),
        ],
    ));
    let snap = editor.render_snapshot("NORMAL", None, None);
    let mut grid = CellGrid::new(40, 5);
    let theme = UiTheme::default();
    render_snapshot_to_grid(&snap, &mut grid, &theme);

    // [sign 2][number 4]text, then 4 spaces, then `■ message`.
    assert_eq!(
        grid.row_text(0).trim_end(),
        "Eq  1 let x = 1;    \u{25a0} unused `x`"
    );
    assert_eq!(
        grid.row_text(1).trim_end(),
        "H   2 let y = 2;    \u{25a0} hint here"
    );
    assert_eq!(grid.get(0, 0).unwrap().fg, theme.diagnostic_error_fg);
    assert_eq!(grid.get(1, 0).unwrap().fg, theme.diagnostic_hint_fg);
    // The error range `x` (column 10) is curled in the error color; the hint is not.
    let curled = grid.get(0, 10).unwrap();
    assert!(curled.modifiers.contains(CellModifiers::UNDERCURL));
    assert_eq!(curled.underline_color, Some(theme.diagnostic_error_fg));
    assert!(
        !grid
            .get(0, 11)
            .unwrap()
            .modifiers
            .contains(CellModifiers::UNDERCURL)
    );
    assert!(
        !grid
            .get(1, 10)
            .unwrap()
            .modifiers
            .contains(CellModifiers::UNDERCURL)
    );
    // The message uses the severity's virtual text colors.
    let msg = grid.get(0, 26).unwrap();
    assert_eq!(
        (msg.fg, msg.bg),
        (theme.diagnostic_error_fg, theme.diagnostic_error_bg)
    );
}
