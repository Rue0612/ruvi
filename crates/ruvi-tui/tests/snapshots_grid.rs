#![forbid(unsafe_code)]
//! Golden `CellGrid` snapshot tests for `ruvi-tui` viewport rendering,
//! rounded floating boxes, wide graphemes, and rare grapheme interning.

use std::path::PathBuf;

use ruvi_core::coords::{ByteIdx, CharIdx};
use ruvi_core::editor::{CmdlineSnapshot, EditorState, FloatId, FloatSnapshot, WindowOptions};
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};
use ruvi_tui::ui::{
    CellGrapheme, CellGrid, CellModifiers, Color, CursorShape, UiTheme, draw_rounded_box,
    gutter_width, render_snapshot_to_grid, viewport_text_size,
};

/// An editor that names files from the working directory, as Ruvi does.
fn editor_in_cwd() -> EditorState {
    let mut editor = EditorState::new();
    let mut statusline = editor.statusline_settings().clone();
    statusline.cwd = std::env::current_dir().ok();
    editor.set_statusline_settings(statusline);
    editor
}

#[test]
fn golden_gutter_cursorline_listchars_tilde_and_statusline() {
    let mut editor = editor_in_cwd();
    let opts = WindowOptions {
        number: true,
        relativenumber: true,
        wrap: true,
        breakindent: true,
        tabstop: 4,
        list: true,
        cursorline: true,
        signcolumn: true,
        ..WindowOptions::default()
    };
    editor.set_window_options(opts.clone());

    let term_cols = 40;
    let term_rows = 8;
    let content = "\tfoo\u{00A0}bar  \nsecond\nthird";
    editor.open_text(content, Some(PathBuf::from("src/main.rs")));
    let line_count = editor.active_buffer().rope().len_lines();
    let (vcols, vrows) = viewport_text_size(term_cols, term_rows, line_count, &opts);
    editor.set_viewport(vcols, vrows);

    // Move cursor onto line 2 ("second"), column 3 ('c' -> offset after "\tfoo\u{00A0}bar  \nsec")
    let line2_start = editor.active_buffer().rope().line_to_char(1);
    editor.set_cursor(CharIdx(line2_start + 2));

    let snapshot = editor.render_snapshot("NORMAL", None, None);
    let mut grid = CellGrid::new(term_cols, term_rows);
    let theme = UiTheme::catppuccin_mocha_transparent();
    render_snapshot_to_grid(&snapshot, &mut grid, &theme);

    let gw = gutter_width(line_count, &opts);
    assert_eq!(gw, 6); // 2 signcolumn + 3 digits + 1 space

    // Row 0: buffer line 1 (1 line above cursor -> relative 1), listchars tab="»   ", nbsp="␣", trail="··"
    let row0 = grid.row_text(0);
    assert_eq!(row0, "    1 »   foo␣bar··");
    // Verify listchars foreground color on tab and trailing spaces
    assert_eq!(grid.get(0, gw).unwrap().fg, theme.whitespace_fg);
    assert_eq!(grid.get(0, gw + 4 + 3).unwrap().fg, theme.whitespace_fg); // nbsp '␣'
    assert_eq!(grid.get(0, gw + 4 + 7).unwrap().fg, theme.whitespace_fg); // first trailing '·'
    assert_eq!(grid.get(0, gw + 4 + 8).unwrap().fg, theme.whitespace_fg); // second trailing '·'
    // Row 0 is not cursorline -> transparent bg
    assert_eq!(grid.get(0, 0).unwrap().bg, Color::Reset);

    // Row 1: cursor line (buffer line 2, number=true & relativenumber=true -> shows absolute line "2")
    let row1 = grid.row_text(1);
    assert_eq!(row1, "    2 second");
    // Entire cursorline row gets cursorline_bg, and active gutter gets gutter_active_fg
    assert_eq!(grid.get(1, 0).unwrap().bg, theme.cursorline_bg);
    assert_eq!(grid.get(1, gw - 2).unwrap().fg, theme.gutter_active_fg);
    assert_eq!(grid.get(1, gw + 2).unwrap().bg, theme.cursorline_bg);
    assert_eq!(grid.get(1, term_cols - 1).unwrap().bg, theme.cursorline_bg);

    // Row 2: buffer line 3 (1 line below cursor -> relative 1)
    assert_eq!(grid.row_text(2), "    1 third");
    assert_eq!(grid.get(2, gw - 2).unwrap().fg, theme.gutter_fg);

    // Rows 3..6 (text_rows = 6): post-EOF tilde lines starting at gutter column
    for r in 3..6 {
        assert_eq!(grid.row_text(r), "      ~");
        assert_eq!(grid.get(r, gw).unwrap().fg, theme.tilde_fg);
    }

    // Statusline on row 6 (term_rows - 2): mode badge, filename, and 1-based cursor row:col ("2:3")
    let status = grid.row_raw_text(6);
    assert!(status.starts_with(" NORMAL  src/main.rs"));
    assert!(status.ends_with(" 2:3 "));
    assert_eq!(grid.get(6, 1).unwrap().fg, theme.statusline_mode_fg);
    assert_eq!(grid.get(6, 1).unwrap().bg, theme.statusline_mode_bg);
    assert!(
        grid.get(6, 1)
            .unwrap()
            .modifiers
            .contains(CellModifiers::BOLD)
    );

    // Normal mode uses Block cursor at visual position (row 1, gutter + 2)
    assert_eq!(grid.cursor_pos(), Some((1, gw + 2)));
    assert_eq!(grid.cursor_shape(), CursorShape::Block);
}

#[test]
fn golden_relativenumber_only_shows_zero_on_cursor_line() {
    let mut editor = editor_in_cwd();
    let opts = WindowOptions {
        number: false,
        relativenumber: true,
        signcolumn: false,
        ..WindowOptions::default()
    };
    editor.set_window_options(opts.clone());
    editor.open_text("alpha\nbeta\ngamma", None);
    let (vcols, vrows) = viewport_text_size(24, 6, 3, &opts);
    editor.set_viewport(vcols, vrows);

    let line2_start = editor.active_buffer().rope().line_to_char(1);
    editor.set_cursor(CharIdx(line2_start));

    let snapshot = editor.render_snapshot("NORMAL", None, None);
    let mut grid = CellGrid::new(24, 6);
    render_snapshot_to_grid(&snapshot, &mut grid, &UiTheme::default());

    assert_eq!(grid.row_text(0), "  1 alpha");
    assert_eq!(grid.row_text(1), "  0 beta");
    assert_eq!(grid.row_text(2), "  1 gamma");
}

#[test]
fn golden_soft_wrap_and_breakindent_continuation_rows() {
    let mut editor = editor_in_cwd();
    let opts = WindowOptions {
        number: true,
        relativenumber: false,
        wrap: true,
        breakindent: true,
        signcolumn: true,
        list: false,
        ..WindowOptions::default()
    };
    editor.set_window_options(opts.clone());
    editor.open_text("  abcdefghijkl\nend", None);

    // term_cols = 14 -> gutter = 6, text_cols = 8
    // "  abcdefghijkl" wraps at 8 cols:
    //   vrow 0: "  abcdef" (line 1)
    //   vrow 1: "  " (breakindent 2) + "ghijkl" (continuation, blank line number!)
    //   vrow 2: "end" (line 2)
    let term_cols = 14;
    let term_rows = 6;
    let (vcols, vrows) = viewport_text_size(term_cols, term_rows, 2, &opts);
    assert_eq!((vcols, vrows), (8, 4));
    editor.set_viewport(vcols, vrows);

    let snapshot = editor.render_snapshot("NORMAL", None, None);
    let mut grid = CellGrid::new(term_cols, term_rows);
    render_snapshot_to_grid(&snapshot, &mut grid, &UiTheme::default());

    assert_eq!(grid.row_text(0), "    1   abcdef");
    assert_eq!(grid.row_text(1), "        ghijkl");
    assert_eq!(grid.row_text(2), "    2 end");
    assert_eq!(grid.row_text(3), "      ~");
}

#[test]
fn golden_dirty_readonly_insert_and_cmdline_modes() {
    let mut editor = editor_in_cwd();
    let opts = WindowOptions::default();
    let bid = editor.open_text("hello", Some(PathBuf::from("notes.txt")));

    let term_cols = 50;
    let term_rows = 6;
    let (vcols, vrows) = viewport_text_size(term_cols, term_rows, 1, &opts);
    editor.set_viewport(vcols, vrows);

    // Make buffer dirty via transaction and readonly via buffer flag
    let tx = Transaction::new(
        ChangeSet::single(
            Edit::new(ByteIdx(5), ByteIdx(5), "!"),
            editor.active_buffer().rope(),
        )
        .unwrap(),
        Some(CharIdx(5)),
        Some(CharIdx(6)),
        None,
        TxOrigin::User,
    );
    editor.commit_active(tx).unwrap();
    editor.buffer_mut(bid).unwrap().set_readonly(true);

    let theme = UiTheme::default();
    let mut grid = CellGrid::new(term_cols, term_rows);

    // Insert mode -> Bar cursor in text area, statusline shows INSERT + [+] + [RO]
    let insert_snap = editor.render_snapshot("INSERT", None, Some("Recording"));
    render_snapshot_to_grid(&insert_snap, &mut grid, &theme);

    let status = grid.row_raw_text(term_rows - 2);
    assert!(status.starts_with(" INSERT  notes.txt [+] [RO]"));
    assert!(status.ends_with(" 1:7 "));
    assert_eq!(grid.row_text(term_rows - 1), "Recording");
    assert_eq!(grid.cursor_shape(), CursorShape::Bar);
    let gw = gutter_width(1, &opts);
    assert_eq!(grid.cursor_pos(), Some((0, gw + 6)));

    // Command mode -> cmdline prompt + cursor placed on bottom row with Bar shape
    let cmd_snap = editor.render_snapshot(
        "COMMAND",
        Some(CmdlineSnapshot {
            prompt: ':',
            text: "wq!".to_owned(),
            cursor_byte: 2,
            completion: None,
        }),
        None,
    );
    render_snapshot_to_grid(&cmd_snap, &mut grid, &theme);

    assert_eq!(grid.row_text(term_rows - 1), ":wq!");
    assert_eq!(grid.cursor_pos(), Some((term_rows - 1, 3)));
    assert_eq!(grid.cursor_shape(), CursorShape::Bar);

    // Completion popup: rows right above the cmdline, under the word being typed.
    let popup = editor.render_snapshot(
        "COMMAND",
        Some(CmdlineSnapshot {
            prompt: ':',
            text: "set wr".to_owned(),
            cursor_byte: 6,
            completion: Some(ruvi_core::editor::CmdlineCompletionSnapshot {
                start_byte: 4,
                items: vec![
                    ("wrap".to_owned(), "Soft-wrap".to_owned()),
                    ("wrapscan".to_owned(), String::new()),
                ],
                selected: Some(1),
                total: 2,
            }),
        }),
        None,
    );
    render_snapshot_to_grid(&popup, &mut grid, &theme);
    assert_eq!(grid.row_text(term_rows - 1), ":set wr");
    assert!(
        grid.row_text(term_rows - 3)
            .contains(" wrap      Soft-wrap")
    );
    assert!(grid.row_text(term_rows - 2).contains(" wrapscan"));
    let bg = |row| grid.get(row, 5).unwrap().bg;
    assert_eq!(bg(term_rows - 2), theme.dialog_selected_bg);
    assert_eq!(bg(term_rows - 3), theme.block_bg());
}

#[test]
fn golden_floating_window_overlay_and_draw_rounded_box() {
    let mut editor = editor_in_cwd();
    editor.open_text("line one\nline two\nline three", None);
    let opts = WindowOptions::default();
    let (vcols, vrows) = viewport_text_size(30, 10, 3, &opts);
    editor.set_viewport(vcols, vrows);

    editor.set_floats(vec![FloatSnapshot {
        id: FloatId(1),
        title: Some("Help".to_owned()),
        lines: vec!["Press q".to_owned(), "to close".to_owned()],
        row: 1,
        col: 6,
        width: 14,
        height: 4,
    }]);

    let snap = editor.render_snapshot("NORMAL", None, None);
    let mut grid = CellGrid::new(30, 10);
    let theme = UiTheme::default();
    render_snapshot_to_grid(&snap, &mut grid, &theme);

    assert_eq!(grid.row_text(1), "    2 ╭ Help ──────╮");
    assert_eq!(grid.row_text(2), "    3 │Press q     │");
    assert_eq!(grid.row_text(3), "      │to close    │");
    assert_eq!(grid.row_text(4), "      ╰────────────╯");

    // Float interior and border use float palette colors
    assert_eq!(grid.get(1, 6).unwrap().fg, theme.float_border_fg);
    assert_eq!(grid.get(1, 6).unwrap().bg, theme.float_bg);
    assert_eq!(grid.get(2, 7).unwrap().fg, theme.float_fg);
    assert_eq!(grid.get(2, 7).unwrap().bg, theme.float_bg);

    // Direct draw_rounded_box smoke check with out-of-bounds clipping
    let mut box_grid = CellGrid::new(10, 4);
    draw_rounded_box(
        &mut box_grid,
        0,
        0,
        10,
        4,
        Some("Box"),
        Color::Rgb(10, 20, 30),
        Color::Rgb(1, 2, 3),
    );
    assert_eq!(box_grid.row_text(0), "╭ Box ───╮");
    assert_eq!(box_grid.row_text(1), "│        │");
    assert_eq!(box_grid.row_text(2), "│        │");
    assert_eq!(box_grid.row_text(3), "╰────────╯");

    // Out-of-bounds coordinates clip safely without panicking
    draw_rounded_box(
        &mut box_grid,
        8,
        8,
        5,
        5,
        Some("OOB"),
        Color::Reset,
        Color::Reset,
    );
}

#[test]
fn wide_graphemes_continuations_and_rare_grapheme_interning() {
    let mut editor = editor_in_cwd();
    let opts = WindowOptions {
        number: false,
        signcolumn: false,
        list: false,
        ..WindowOptions::default()
    };
    editor.set_window_options(opts.clone());
    // "🦀界a": two 2-column graphemes + one 1-column char = 5 display columns
    editor.open_text("🦀界a", None);
    let (vcols, vrows) = viewport_text_size(12, 4, 1, &opts);
    editor.set_viewport(vcols, vrows);

    let snap = editor.render_snapshot("NORMAL", None, None);
    let mut grid = CellGrid::new(12, 4);
    render_snapshot_to_grid(&snap, &mut grid, &UiTheme::default());

    assert_eq!(grid.row_text(0), "🦀界a");
    // Column 0: 🦀, Column 1: continuation spacer
    assert_eq!(
        grid.resolve_grapheme(&grid.get(0, 0).unwrap().grapheme),
        "🦀"
    );
    assert!(!grid.get(0, 0).unwrap().is_continuation);
    assert!(grid.get(0, 1).unwrap().is_continuation);
    // Column 2: 界, Column 3: continuation spacer
    assert_eq!(
        grid.resolve_grapheme(&grid.get(0, 2).unwrap().grapheme),
        "界"
    );
    assert!(!grid.get(0, 2).unwrap().is_continuation);
    assert!(grid.get(0, 3).unwrap().is_continuation);
    // Column 4: 'a'
    assert_eq!(
        grid.resolve_grapheme(&grid.get(0, 4).unwrap().grapheme),
        "a"
    );
    assert!(!grid.get(0, 4).unwrap().is_continuation);

    // Rare grapheme (>24 bytes) interning and deduplication + copy_from preservation
    let rare = "👩\u{200D}🔬\u{FE0F}\u{0301}\u{0302}\u{0303}\u{0304}\u{0305}\u{0306}";
    assert!(rare.len() > 24);

    let mut raw_grid = CellGrid::new(6, 2);
    raw_grid.set_cell(
        0,
        0,
        rare,
        Color::Rgb(100, 200, 250),
        Color::Reset,
        None,
        CellModifiers::BOLD,
    );
    raw_grid.set_cell(
        0,
        2,
        rare,
        Color::Reset,
        Color::Reset,
        None,
        CellModifiers::NONE,
    );

    assert_eq!(raw_grid.interner().len(), 1);
    assert!(matches!(
        raw_grid.get(0, 0).unwrap().grapheme,
        CellGrapheme::Interned(_)
    ));
    assert_eq!(
        raw_grid.get(0, 0).unwrap().grapheme,
        raw_grid.get(0, 2).unwrap().grapheme
    );
    assert_eq!(
        raw_grid.resolve_grapheme(&raw_grid.get(0, 0).unwrap().grapheme),
        rare
    );

    let mut cloned = CellGrid::new(1, 1);
    cloned.copy_from(&raw_grid);
    assert_eq!(cloned.interner().len(), 1);
    assert_eq!(
        cloned.resolve_grapheme(&cloned.get(0, 0).unwrap().grapheme),
        rare
    );
}

#[test]
fn wrapped_exact_text_cols_eol_insert_keeps_bar_cursor_visible() {
    let mut editor = editor_in_cwd();
    let opts = WindowOptions {
        number: true,
        signcolumn: true,
        wrap: true,
        ..WindowOptions::default()
    };
    editor.set_window_options(opts.clone());

    let term_cols = 14; // gutter = 6, text_cols = 8
    let term_rows = 6;
    let (vcols, vrows) = viewport_text_size(term_cols, term_rows, 1, &opts);
    assert_eq!((vcols, vrows), (8, 4));
    editor.set_viewport(vcols, vrows);

    // Line length == text_cols (8 chars), cursor at EOL (char idx 8) in Insert mode.
    editor.open_text("abcdefgh", None);
    editor.set_cursor(CharIdx(8));

    let snap = editor.render_snapshot("INSERT", None, None);
    let mut grid = CellGrid::new(term_cols, term_rows);
    render_snapshot_to_grid(&snap, &mut grid, &UiTheme::default());

    let gw = gutter_width(1, &opts);
    assert_eq!(gw, 6);
    assert_eq!(grid.row_text(0), "    1 abcdefgh");
    assert_eq!(grid.cursor_shape(), CursorShape::Bar);
    assert_eq!(grid.cursor_pos(), Some((0, gw + vcols - 1)));
}

/// A docked box under the only window, with no tabline, moves the statusline
/// up instead of covering it.
#[test]
fn a_docked_box_leaves_the_statusline_of_a_single_window() {
    const ROWS: u16 = 10;
    const DOCKED: u16 = 2;
    let mut editor = editor_in_cwd();
    let mut grid = CellGrid::new(40, ROWS);
    let theme = UiTheme::default();
    for docked in [0, DOCKED] {
        editor.set_tab_dock_rows(editor.active_tab_id(), docked);
        let snapshot = editor.render_snapshot("NORMAL", None, None);
        render_snapshot_to_grid(&snapshot, &mut grid, &theme);
        let statusline = grid.row_raw_text(ROWS - 2 - docked);
        assert!(statusline.starts_with(" NORMAL "), "{statusline}");
    }
}
