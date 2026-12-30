#![forbid(unsafe_code)]
//! Regression tests for bounded pane rendering: horizontal viewport clipping,
//! wide graphemes at viewport edges, large/malformed highlight range sets, and
//! incremental wrap prefix widths with tabs, indent guides, and diagnostics.

use std::fmt::Write as _;
use std::time::Instant;

use ruvi_core::coords::{BufferRow, DisplayCol};
use ruvi_core::diagnostics::{Diagnostic, DiagnosticSeverity};
use ruvi_core::diff::DiffRowKind;
use ruvi_core::editor::{EditorState, WindowOptions};
use ruvi_core::indent_guides::GuideRow;
use ruvi_core::tx::BufferVersion;
use ruvi_tui::ui::{CellGrid, CellModifiers, UiTheme, gutter_width, render_snapshot_to_grid};

fn plain_options(wrap: bool, tabstop: u8) -> WindowOptions {
    WindowOptions {
        number: false,
        relativenumber: false,
        signcolumn: false,
        foldcolumn: false,
        list: false,
        cursorline: false,
        wrap,
        breakindent: false,
        tabstop,
        ..WindowOptions::default()
    }
}

#[test]
fn long_unwrapped_line_with_horizontal_scroll_renders_visible_slice() {
    let mut editor = EditorState::new();
    editor.set_window_options(plain_options(false, 4));
    let mut line = String::with_capacity(20_000);
    for i in 0..2_000 {
        let _ = write!(line, "{i:09} ");
    }
    editor.open_text(&line, None);
    editor.sync_visible_viewports(40, 5, gutter_width);

    let mut snap = editor.render_snapshot("NORMAL", None, None);
    let left = 5_000;
    snap.left_col = DisplayCol(left);
    snap.windows[0].left_col = DisplayCol(left);
    // Highlight the first 10 visible bytes starting at `left`.
    snap.windows[0]
        .search_highlights
        .insert(BufferRow(0), vec![(left, left + 10)]);

    let mut grid = CellGrid::new(40, 5);
    let theme = UiTheme::catppuccin_mocha_transparent();
    render_snapshot_to_grid(&snap, &mut grid, &theme);

    assert_eq!(grid.row_text(0), line[left..left + 40].trim_end());
    for col in 0..10 {
        let cell = grid.get(0, col).unwrap();
        assert_eq!((Some(cell.fg), cell.bg), (theme.search_fg, theme.search_bg));
    }
    assert_ne!(grid.get(0, 10).unwrap().bg, theme.search_bg);
}

#[test]
fn wide_graphemes_straddling_left_and_right_viewport_edges() {
    let mut editor = EditorState::new();
    editor.set_window_options(plain_options(false, 4));
    // Each CJK char is 2 display columns:
    // "漢"(0..2), "字"(2..4), "テ"(4..6), "ス"(6..8), "ト"(8..10)
    editor.open_text("漢字テスト", None);
    editor.sync_visible_viewports(5, 4, gutter_width);

    let mut snap = editor.render_snapshot("NORMAL", None, None);
    // Scroll to col 1: splits "漢" at the left edge (spacer at col 0),
    // shows "字"(cols 1..3), "テ"(cols 3..5).
    snap.left_col = DisplayCol(1);
    snap.windows[0].left_col = DisplayCol(1);
    // Highlight "漢" (bytes 0..3) so the left-edge spacer keeps its highlight bg.
    snap.windows[0]
        .search_highlights
        .insert(BufferRow(0), vec![(0, 3)]);

    let mut grid = CellGrid::new(5, 4);
    let theme = UiTheme::catppuccin_mocha_transparent();
    render_snapshot_to_grid(&snap, &mut grid, &theme);

    let spacer = grid.get(0, 0).unwrap();
    assert_eq!(grid.resolve_grapheme(&spacer.grapheme), " ");
    assert_eq!(spacer.bg, theme.search_bg);
    assert_eq!(
        grid.resolve_grapheme(&grid.get(0, 1).unwrap().grapheme),
        "字"
    );
    assert!(grid.get(0, 2).unwrap().is_continuation);
    assert_eq!(
        grid.resolve_grapheme(&grid.get(0, 3).unwrap().grapheme),
        "テ"
    );
    assert!(grid.get(0, 4).unwrap().is_continuation);

    // Width 4 at left_col 1: "漢" spacer at col 0, "字" at 1..3, "テ" clipped to spacer at col 3.
    let mut grid_clip = CellGrid::new(4, 4);
    render_snapshot_to_grid(&snap, &mut grid_clip, &theme);
    assert_eq!(
        grid_clip.resolve_grapheme(&grid_clip.get(0, 0).unwrap().grapheme),
        " "
    );
    assert_eq!(
        grid_clip.resolve_grapheme(&grid_clip.get(0, 1).unwrap().grapheme),
        "字"
    );
    assert_eq!(
        grid_clip.resolve_grapheme(&grid_clip.get(0, 3).unwrap().grapheme),
        " "
    );
}

#[test]
fn thousands_of_unsorted_overlapping_and_mid_utf8_ranges_render_accurately() {
    let mut editor = EditorState::new();
    editor.set_window_options(plain_options(false, 4));
    // Repeat "café " (6 bytes, 5 display cols) 1000 times = 6000 bytes.
    let unit = "café ";
    let line = unit.repeat(1000);
    editor.open_text(&line, None);
    editor.sync_visible_viewports(30, 5, gutter_width);

    let mut snap = editor.render_snapshot("NORMAL", None, None);
    // Build 2000 unsorted, overlapping, inverted, and mid-UTF-8 search ranges.
    let mut search_ranges = Vec::with_capacity(2005);
    for i in (0..1000).rev() {
        let base = i * unit.len();
        // Byte `base + 4` is inside 'é' (base+3..base+5); snapping must cover all of 'é'.
        search_ranges.push((base + 4, base + 5));
        search_ranges.push((base + 3, base + 4));
    }
    search_ranges.push((10, 5)); // inverted -> ignored
    search_ranges.push((999_999, 1_000_050)); // out-of-bounds -> ignored
    snap.windows[0]
        .search_highlights
        .insert(BufferRow(0), search_ranges);
    // Current search match on the second "caf" (bytes 6..9).
    snap.windows[0].current_search_match = Some((BufferRow(0), 6, 9));
    // Inline diff on first "ca" (bytes 0..2).
    std::sync::Arc::make_mut(&mut snap.windows[0].diff_highlights)
        .insert(BufferRow(0), DiffRowKind::Modified);
    snap.windows[0]
        .diff_inline
        .insert(BufferRow(0), vec![(0, 2)]);

    let mut grid = CellGrid::new(30, 5);
    let theme = UiTheme::catppuccin_mocha_transparent();
    render_snapshot_to_grid(&snap, &mut grid, &theme);

    // Row 0 starts with "café café ":
    // cols 0..2 = "ca" (inline diff), col 2 = 'f' (diff change), col 3 = 'é' (search), col 4 = ' '
    // cols 5..8 = "caf" (cur_search), col 8 = 'é' (search)
    assert_eq!(grid.get(0, 0).unwrap().bg, theme.diff.text_bg);
    assert_eq!(grid.get(0, 1).unwrap().bg, theme.diff.text_bg);
    assert_eq!(grid.get(0, 2).unwrap().bg, theme.diff.change_bg);
    assert_eq!(grid.get(0, 3).unwrap().bg, theme.search_bg);
    assert_eq!(grid.get(0, 4).unwrap().bg, theme.diff.change_bg);
    assert_eq!(grid.get(0, 5).unwrap().bg, theme.cursearch_bg);
    assert_eq!(grid.get(0, 6).unwrap().bg, theme.cursearch_bg);
    assert_eq!(grid.get(0, 7).unwrap().bg, theme.cursearch_bg);
    assert_eq!(grid.get(0, 8).unwrap().bg, theme.search_bg);
    assert_eq!(
        grid.get(0, 5).unwrap().modifiers,
        CellModifiers::MARKED | CellModifiers::MARKED_SUBTLE
    );
    assert_eq!(
        grid.get(0, 8).unwrap().modifiers,
        CellModifiers::MARKED_SUBTLE
    );
}

#[test]
fn pane_search_matches_emit_distinct_sgr_under_no_color() {
    use ruvi_tui::tui::FrameSerializer;

    let mut editor = EditorState::new();
    editor.set_window_options(plain_options(false, 4));
    editor.open_text("foo bar foo", None);
    editor.sync_visible_viewports(20, 4, gutter_width);

    let mut snap = editor.render_snapshot("NORMAL", None, None);
    snap.windows[0]
        .search_highlights
        .insert(BufferRow(0), vec![(0, 3), (8, 11)]);
    snap.windows[0].current_search_match = Some((BufferRow(0), 0, 3));

    let mut grid = CellGrid::new(20, 4);
    let theme = UiTheme::default();
    render_snapshot_to_grid(&snap, &mut grid, &theme);

    let mut no_color = FrameSerializer::with_no_color(true);
    let nc_out = String::from_utf8_lossy(no_color.serialize(&grid)).into_owned();
    assert!(!nc_out.contains("\x1b[38;"), "{nc_out:?}");
    assert!(!nc_out.contains("\x1b[48;"), "{nc_out:?}");
    assert!(!nc_out.contains("\x1b[58;"), "{nc_out:?}");
    let first_foo = nc_out.find("foo").expect("current match");
    let bar = nc_out.find("bar").expect("plain text");
    let second_foo = nc_out[bar..].find("foo").expect("other match") + bar;
    assert!(nc_out[..first_foo].contains("\x1b[7m"), "{nc_out:?}");
    assert!(nc_out[..first_foo].contains("\x1b[4m"), "{nc_out:?}");
    let other_seg = &nc_out[bar..second_foo];
    assert!(other_seg.contains("\x1b[4m"), "{other_seg:?}");
    assert!(!other_seg.contains("\x1b[7m"), "{other_seg:?}");

    let mut color = FrameSerializer::with_no_color(false);
    let color_out = String::from_utf8_lossy(color.serialize(&grid)).into_owned();
    let c_first_foo = color_out.find("foo").expect("current match");
    let c_second_foo = color_out[c_first_foo + 3..]
        .find("foo")
        .expect("other match")
        + c_first_foo
        + 3;
    assert!(
        !color_out[..c_second_foo + 3].contains("\x1b[7m"),
        "{color_out:?}"
    );
    assert!(
        !color_out[..c_second_foo + 3].contains("\x1b[4m"),
        "{color_out:?}"
    );
}

#[test]
fn wrapped_continuation_rows_with_tabs_indent_underlines_and_diagnostics() {
    let mut editor = EditorState::new();
    let mut opts = plain_options(true, 4);
    opts.breakindent = true;
    editor.set_window_options(opts);

    // Leading 2 spaces (breakindent = 2), followed by text + tabs spanning multiple wrapped rows.
    let line = "  abc\tdef\tghi\tjkl\tmno\tpqr";
    let id = editor.open_text(line, None);
    let diag = Diagnostic {
        range: 10..13, // "ghi"
        severity: DiagnosticSeverity::Error,
        message: "err".to_owned(),
        source: None,
        code: None,
        server: "ls".to_owned(),
    };
    assert!(editor.publish_diagnostics(id, "ls", BufferVersion::default(), vec![diag]));
    editor.sync_visible_viewports(12, 8, gutter_width);

    let mut snap = editor.render_snapshot("NORMAL", None, None);
    snap.windows[0].indent_guides.insert(
        BufferRow(0),
        GuideRow {
            cells: Vec::new(),
            underlines: vec![(6, 9)], // "def"
        },
    );

    let mut grid = CellGrid::new(12, 8);
    let theme = UiTheme::catppuccin_mocha_transparent();
    render_snapshot_to_grid(&snap, &mut grid, &theme);

    // Collect rendered rows and locate "def" (underlined) and "ghi" (undercurled).
    let mut found_def_underline = 0usize;
    let mut found_ghi_undercurl = 0usize;
    for r in 0..6 {
        let text = grid.row_text(r);
        if let Some(pos) = text.find("def") {
            for c in pos..pos + 3 {
                let col = u16::try_from(c).unwrap();
                let cell = grid.get(r, col).unwrap();
                assert!(
                    cell.modifiers.contains(CellModifiers::UNDERLINE),
                    "expected underline at row {r} col {col}"
                );
                found_def_underline += 1;
            }
        }
        if let Some(pos) = text.find("ghi") {
            for c in pos..pos + 3 {
                let col = u16::try_from(c).unwrap();
                let cell = grid.get(r, col).unwrap();
                assert!(
                    cell.modifiers.contains(CellModifiers::UNDERCURL),
                    "expected undercurl at row {r} col {col}"
                );
                found_ghi_undercurl += 1;
            }
        }
    }
    assert_eq!(found_def_underline, 3);
    assert_eq!(found_ghi_undercurl, 3);
}

#[test]
fn hundred_kb_single_line_unwrapped_and_wrapped_render_performance() {
    let theme = UiTheme::catppuccin_mocha_transparent();
    // 100 KB single line with periodic tabs and ASCII text.
    let chunk = "abcdefghij\tklmnopqrst\tuvwxyz0123\t456789ABCD\t";
    let line = chunk.repeat(100_000 / chunk.len() + 1);
    assert!(line.len() >= 100_000);

    // 1. Unwrapped 100 KB line with 5,000 search highlight ranges.
    let mut unwrapped_editor = EditorState::new();
    unwrapped_editor.set_window_options(plain_options(false, 4));
    unwrapped_editor.open_text(&line, None);
    unwrapped_editor.sync_visible_viewports(120, 42, gutter_width);

    let mut unwrapped_snap = unwrapped_editor.render_snapshot("NORMAL", None, None);
    let ranges: Vec<(usize, usize)> = (0..5_000).map(|i| (i * 20, i * 20 + 5)).collect();
    unwrapped_snap.windows[0]
        .search_highlights
        .insert(BufferRow(0), ranges);
    unwrapped_snap.left_col = DisplayCol(500);
    unwrapped_snap.windows[0].left_col = DisplayCol(500);

    let mut grid = CellGrid::new(120, 42);
    // Warm up once, then measure.
    render_snapshot_to_grid(&unwrapped_snap, &mut grid, &theme);
    let t0 = Instant::now();
    render_snapshot_to_grid(&unwrapped_snap, &mut grid, &theme);
    let unwrapped_us = t0.elapsed().as_micros();

    // 2. Wrapped 100 KB line rendered across 40 screen rows.
    let mut wrapped_editor = EditorState::new();
    wrapped_editor.set_window_options(plain_options(true, 4));
    wrapped_editor.open_text(&line, None);
    wrapped_editor.sync_visible_viewports(120, 42, gutter_width);

    let wrapped_snap = wrapped_editor.render_snapshot("NORMAL", None, None);
    render_snapshot_to_grid(&wrapped_snap, &mut grid, &theme);
    let t1 = Instant::now();
    render_snapshot_to_grid(&wrapped_snap, &mut grid, &theme);
    let wrapped_us = t1.elapsed().as_micros();

    eprintln!("100KB render latency: unwrapped={unwrapped_us}us, wrapped_40_rows={wrapped_us}us");
}
