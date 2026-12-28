#![forbid(unsafe_code)]
//! Gate 2 empirical challenger boundary and PTY regression tests for `ruvi`.

#[path = "../../test-support/needs.rs"]
mod needs;

use needs::Need;
use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::tempdir;

#[path = "challenger_regressions/pty.rs"]
mod pty;

use pty::run_ruvi_pty_screen;

const RUVI_BIN: &str = env!("CARGO_BIN_EXE_ruvi");

#[test]
fn pty_theme_cycle_missing_parent_and_malformed_config_fall_back_gracefully() {
    if !needs::available(&[Need::Terminal]) {
        return;
    }
    let dir = tempdir().unwrap();
    let cfg_dir = dir.path().join("config").join("ruvi");
    let themes_dir = cfg_dir.join("themes");
    fs::create_dir_all(&themes_dir).unwrap();

    // Theme cycle A -> B -> A + malformed config.toml
    fs::write(themes_dir.join("a.toml"), "inherits = \"b\"\n").unwrap();
    fs::write(themes_dir.join("b.toml"), "inherits = \"a\"\n").unwrap();
    fs::write(cfg_dir.join("config.toml"), "number = [broken\n").unwrap();
    let (rc1, scr1) = run_ruvi_pty_screen(&[], dir.path(), 10, 40, &[(b"\x1b[?2026l", b":q\r")]);
    assert_eq!(rc1, 0);
    // A malformed config.toml means defaults, so the `:q` completion popup is
    // open over the statusline row when the screen is captured.
    assert!(scr1[8].contains("[No Name]") || scr1[..9].iter().any(|row| row.contains("quit")));

    // Valid config pointing at cyclic theme -> falls back to builtin catppuccin-mocha
    fs::write(
        cfg_dir.join("config.toml"),
        "config_version = 2\ntheme = \"a\"\n[cmdline_completion]\nenabled = false\n",
    )
    .unwrap();
    let (rc2, scr2) = run_ruvi_pty_screen(&[], dir.path(), 10, 40, &[(b"\x1b[?2026l", b":q\r")]);
    assert_eq!(rc2, 0);
    assert!(scr2[8].contains("[No Name]"));

    // Missing theme parent -> falls back gracefully
    fs::write(themes_dir.join("orphan.toml"), "inherits = \"missing\"\n").unwrap();
    fs::write(
        cfg_dir.join("config.toml"),
        "config_version = 2\ntheme = \"orphan\"\n[cmdline_completion]\nenabled = false\n",
    )
    .unwrap();
    let (rc3, scr3) = run_ruvi_pty_screen(&[], dir.path(), 10, 40, &[(b"\x1b[?2026l", b":q\r")]);
    assert_eq!(rc3, 0);
    assert!(scr3[8].contains("[No Name]"));
}

#[test]
fn pty_cli_existing_colon_filename_opens_without_splitting_coords() {
    if !needs::available(&[Need::Terminal]) {
        return;
    }
    let xdg = tempdir().unwrap();
    let work = tempdir().unwrap();
    let colon_file = work.path().join("a:10:20");
    fs::write(&colon_file, "colon-payload\n").unwrap();

    let (rc, scr) = run_ruvi_pty_screen(
        &[colon_file.to_str().unwrap()],
        xdg.path(),
        10,
        40,
        &[(b"\x1b[?2026l", b":q\r")],
    );
    assert_eq!(rc, 0);
    assert!(scr[0].contains("colon-payload"));
}

/// Regression test for `handle_mouse_event` in `crates/ruvi/src/main.rs`:
/// `entry.byte_range.start` is line-relative, not buffer-global, so passing it to
/// `buf.rope().byte_to_char(...)` breaks mouse clicks on wrapped continuation rows
/// after line 0.
#[test]
fn pty_mouse_click_on_wrapped_line_continuation_after_line_zero() {
    if !needs::available(&[Need::Terminal]) {
        return;
    }
    let xdg = tempdir().unwrap();
    let work = tempdir().unwrap();
    let f = work.path().join("wrap.txt");
    fs::write(&f, "first\n0123456789abcdefghij\n").unwrap();

    // Terminal 20x10 -> gutter=6, text_cols=14.
    // Row 0: "    1 first"
    // Row 1: "    2 0123456789abcd"
    // Row 2: "      efghij"
    // Click 1-based (row=3, col=7) -> 0-based (row=2, col=6 = 'e' at line 2 col 15 -> "2:15").
    let (rc, screen) = run_ruvi_pty_screen(
        &[f.to_str().unwrap()],
        xdg.path(),
        10,
        20,
        &[(b"\x1b[?2026l", b"\x1b[<0;7;3M"), (b"\x1b[?2026l", b":q\r")],
    );
    assert_eq!(rc, 0);
    assert!(
        screen[8].contains("2:15"),
        "expected statusline cursor 2:15 on wrapped continuation click, got statusline: {:?}",
        screen[8]
    );
}

/// Regression test for `handle_mouse_event` in `crates/ruvi/src/main.rs`:
/// mouse column must map display columns through `DisplayMap::visual_to_buffer`
/// rather than treating screen columns as raw character offsets (which breaks on tabs).
#[test]
fn pty_mouse_click_after_tab_uses_display_columns() {
    if !needs::available(&[Need::Terminal]) {
        return;
    }
    let xdg = tempdir().unwrap();
    let work = tempdir().unwrap();
    let f = work.path().join("tabs.txt");
    fs::write(&f, "\thello_world\n").unwrap();

    // Terminal 40x10 -> gutter=6, tabstop=8 -> '\t' spans screen cols 6..14, 'h' is at 0-based col 14 (1-based 15).
    // Click 1-based (row=1, col=15) -> should place cursor on 'h' ("1:2"), not 'd' ("1:9").
    let (rc, screen) = run_ruvi_pty_screen(
        &[f.to_str().unwrap()],
        xdg.path(),
        10,
        40,
        &[
            (b"\x1b[?2026l", b"\x1b[<0;15;1M"),
            (b"\x1b[?2026l", b":q\r"),
        ],
    );
    assert_eq!(rc, 0);
    assert!(
        screen[8].contains("1:2"),
        "expected statusline cursor 1:2 when clicking 'h' after tab, got statusline: {:?}",
        screen[8]
    );
}

#[test]
fn pty_mouse_click_breakindent_wide_graphemes_and_nowrap_horizontal_scroll() {
    if !needs::available(&[Need::Terminal]) {
        return;
    }
    let xdg = tempdir().unwrap();
    let work = tempdir().unwrap();

    // 1. Wrapped line with breakindent (2 spaces) + wide graphemes ("  🦀界abcdefghij")
    // Terminal 20x10 -> gutter=6, text_cols=14.
    // vrow 0: "  🦀界abcdefgh" (2 + 2 + 2 + 8 = 14)
    // vrow 1: "  " (breakindent=2) + "ij" -> 'i' is at 0-based col 8 (1-based 9), row 1 (1-based 2).
    // Click on 'i' (1-based row=2, col=9) -> char 13 (1-based 1:13).
    let f_wrap = work.path().join("bi_wide.txt");
    fs::write(&f_wrap, "  🦀界abcdefghij\n").unwrap();
    let (rc1, scr1) = run_ruvi_pty_screen(
        &[f_wrap.to_str().unwrap()],
        xdg.path(),
        10,
        20,
        &[(b"\x1b[?2026l", b"\x1b[<0;9;2M"), (b"\x1b[?2026l", b":q\r")],
    );
    assert_eq!(rc1, 0);
    assert!(
        scr1[8].contains("1:13"),
        "expected statusline 1:13 on breakindent continuation click, got {:?}",
        scr1[8]
    );

    // Clicking second column of wide emoji '🦀' (screen col 9 = 1-based 10, row 1) lands on '🦀' (1:3)
    let (rc2, scr2) = run_ruvi_pty_screen(
        &[f_wrap.to_str().unwrap()],
        xdg.path(),
        10,
        20,
        &[
            (b"\x1b[?2026l", b"\x1b[<0;10;1M"),
            (b"\x1b[?2026l", b":q\r"),
        ],
    );
    assert_eq!(rc2, 0);
    assert!(
        scr2[8].contains("1:3"),
        "expected statusline 1:3 when clicking second half of 🦀, got {:?}",
        scr2[8]
    );

    // 2. wrap = false with horizontal left_col scrolling:
    // Toggle wrap off (` uw`), jump `$` on a 30-char line in 20x10 (text_cols=14 -> left_col=16),
    // then click first text cell (gutter=6 -> 1-based col 7, row 1) -> lands at 1:17!
    let f_nowrap = work.path().join("nowrap.txt");
    fs::write(&f_nowrap, "0123456789ABCDEFGHIJKLMNOPQRST\n").unwrap();
    let (rc3, scr3) = run_ruvi_pty_screen(
        &[f_nowrap.to_str().unwrap()],
        xdg.path(),
        10,
        20,
        &[
            (b"\x1b[?2026l", b" uw$"),
            (b"1:30", b"\x1b[<0;7;1M"),
            (b"\x1b[?2026l", b":q\r"),
        ],
    );
    assert_eq!(rc3, 0);
    assert!(
        scr3[8].contains("1:17"),
        "expected statusline 1:17 when clicking scrolled nowrap line, got {:?}",
        scr3[8]
    );
}

/// Regression test for Wave 2A layout/diff/TUI edge cases:
/// - Degenerate terminal sizes (`1x1`, `2x2`, `80x1`, `80x2`) keep the active `second`-leaf split visible
/// - Diff mode with 1, 2, and 3 diff windows, edits/undos without prior viewport sync, and `]c`/`[c` across buffers
/// - `scrollbind` clamps sibling `top_visual_row` to shorter buffer bounds
/// - C0/C1/BiDi escape sequences in tab labels, split filenames, diff lines, and quickfix entries never reach `CellGrid`
#[test]
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
fn wave2a_layout_degenerate_diff_scrollbind_and_sanitization() {
    use ruvi_core::coords::{BufferRow, CharIdx, VisualRow};
    use ruvi_core::editor::{EditorState, QfWindowKind};
    use ruvi_core::layout::SplitAxis;
    use ruvi_core::quickfix::{DiagSeverity, QuickfixEntry};
    use ruvi_modal::{KeySequence, ModalEngine, ScopeContext};
    use ruvi_tui::ui::grid::CellGrid;
    use ruvi_tui::ui::{UiTheme, gutter_width, render_snapshot_to_grid, tabline_hit_test};

    let press_all = |engine: &mut ModalEngine, editor: &mut EditorState, keys: &str| {
        let seq = KeySequence::parse(keys).unwrap();
        for &kp in seq.as_slice() {
            let mut ctx = ScopeContext::new(editor.active_buffer_id());
            if let Some(ft) = editor.active_buffer().filetype() {
                ctx = ctx.with_filetype(ft);
            }
            for a in engine.handle_key(kp, &ctx) {
                let _ = engine.execute_action(a, editor);
            }
        }
    };

    let theme = UiTheme::catppuccin_mocha_transparent();

    // 1. Degenerate terminal sizes with active window in `second` leaf
    let mut ed_deg = EditorState::new();
    ed_deg.open_text("hello world\nsecond line\n🦀 café\n", None);
    let _w2 = ed_deg.split_active(SplitAxis::Vertical, true);
    let w3 = ed_deg.split_active(SplitAxis::Horizontal, true);
    assert_eq!(ed_deg.active_window_id(), w3);
    for (cols, rows) in [(1, 1), (2, 2), (2, 10), (10, 2), (80, 1), (80, 2), (3, 3)] {
        ed_deg.sync_visible_viewports(cols, rows, gutter_width);
        let snap = ed_deg.render_snapshot("NORMAL", None, None);
        let mut grid = CellGrid::new(cols, rows);
        render_snapshot_to_grid(&snap, &mut grid, &theme);
        assert!(
            snap.windows.iter().any(|w| w.window_id == w3),
            "active second-leaf window {w3:?} dropped at {cols}x{rows}"
        );
    }

    // 2. Diff mode: 1 vs 2 vs 3 diff windows, edits/undos without viewport sync, and ]c/[c
    let mut engine = ModalEngine::new();
    let mut ed_diff = EditorState::new();
    ed_diff.open_text("café\nline2\nline3\n", None);
    let dw1 = ed_diff.active_window_id();
    ed_diff.set_active_diff(true);
    ed_diff.sync_visible_viewports(80, 24, gutter_width);
    let snap1 = ed_diff.render_snapshot("NORMAL", None, None);
    assert!(snap1.windows[0].diff_highlights.is_empty());

    let dw2 = ed_diff.split_active(SplitAxis::Vertical, true);
    ed_diff.open_text("cafè\nline2\nadded\nline3\n", None);
    ed_diff.enable_diff_pair(dw1, dw2);
    ed_diff.sync_visible_viewports(80, 24, gutter_width);

    let mut grid_diff = CellGrid::new(80, 24);
    press_all(&mut engine, &mut ed_diff, "gglD");
    let snap_shrunk_nosync = ed_diff.render_snapshot("NORMAL", None, None);
    render_snapshot_to_grid(&snap_shrunk_nosync, &mut grid_diff, &theme);
    press_all(&mut engine, &mut ed_diff, "u");
    let snap_undone_nosync = ed_diff.render_snapshot("NORMAL", None, None);
    render_snapshot_to_grid(&snap_undone_nosync, &mut grid_diff, &theme);

    ed_diff.focus_window(dw1);
    ed_diff.set_cursor(CharIdx(0));
    assert!(ed_diff.jump_diff_hunk(true, 1));
    assert_eq!(ed_diff.cursor_row_byte_col().0, BufferRow(2));
    assert!(ed_diff.jump_diff_hunk(false, 1));
    assert_eq!(ed_diff.cursor_row_byte_col().0, BufferRow(0));

    let dw3 = ed_diff.split_active(SplitAxis::Vertical, true);
    ed_diff.open_text("café\nDIFF3\nline3\n", None);
    ed_diff.set_active_diff(true);
    ed_diff.sync_visible_viewports(90, 24, gutter_width);
    ed_diff.focus_window(dw3);
    ed_diff.set_cursor(CharIdx(0));
    assert!(ed_diff.jump_diff_hunk(true, 1));
    ed_diff.focus_window(dw2);
    ed_diff.sync_visible_viewports(90, 24, gutter_width);
    let snap_3w = ed_diff.render_snapshot("NORMAL", None, None);
    let mut grid3 = CellGrid::new(90, 24);
    render_snapshot_to_grid(&snap_3w, &mut grid3, &theme);
    assert!(
        !snap_3w
            .windows
            .iter()
            .find(|w| w.window_id == dw2)
            .unwrap()
            .diff_highlights
            .is_empty()
    );

    // 3. scrollbind clamping on shorter sibling buffer
    let mut ed_sb = EditorState::new();
    let long_text: String = (0..50).map(|i| format!("left line {i}\n")).collect();
    ed_sb.open_text(&long_text, None);
    let sw1 = ed_sb.active_window_id();
    let sw2 = ed_sb.split_active(SplitAxis::Vertical, true);
    ed_sb.open_text("right 0\nright 1\n", None);
    ed_sb.set_window_scrollbind(sw1, true);
    ed_sb.set_window_scrollbind(sw2, true);
    ed_sb.sync_visible_viewports(80, 20, gutter_width);
    ed_sb.focus_window(sw1);
    ed_sb.scroll_active_vertical(40);
    assert!(ed_sb.window(sw2).unwrap().top_visual_row.0 <= 2);
    ed_sb.scroll_active_vertical(-100);
    assert_eq!(ed_sb.window(sw1).unwrap().top_visual_row, VisualRow(0));
    // 4. C0/C1/BiDi escape injection across tabline, split filenames, diff lines, and quickfix
    let dir = tempdir().unwrap();
    let evil_path = dir
        .path()
        .join("evil\x1b[31m\x07\u{009B}2J\u{202E}file.txt");
    fs::write(&evil_path, "safe\x1b[31m\u{0085}\u{202E}line\nsecond").unwrap();
    let mut ed_sec = EditorState::new();
    let b1 = ed_sec.open_file(&evil_path).unwrap();
    let t1 = ed_sec.active_tab_id();
    let t2 = ed_sec.new_tab();
    let wa = ed_sec.active_window_id();
    let wb = ed_sec.split_active(SplitAxis::Vertical, true);
    ed_sec.open_text("safe\x1b[32m\u{0090}\u{202E}changed\nsecond", None);
    ed_sec.enable_diff_pair(wa, wb);
    ed_sec.quickfix_mut().set_entries(vec![QuickfixEntry {
        buffer_id: Some(b1),
        path: evil_path,
        row: BufferRow(0),
        col: 0,
        text: "qf\x1b[31m\u{009B}msg\u{202E}".to_owned(),
        severity: DiagSeverity::Error,
    }]);
    let _qf_w = ed_sec.open_quickfix_window(QfWindowKind::Quickfix);
    ed_sec.sync_visible_viewports(100, 30, gutter_width);
    let mut snap_sec = ed_sec.render_snapshot("NORMAL", None, Some("st\x1b[33m\u{202E}msg"));
    snap_sec.tabs[0].label = "tabA\x1b[31m\u{009B}\u{202E}🦀".to_owned();
    snap_sec.tabs[1].label = "tabB\u{2066}\x07\u{0085}".to_owned();

    let mut grid_sec = CellGrid::new(100, 30);
    render_snapshot_to_grid(&snap_sec, &mut grid_sec, &theme);
    for r in 0..grid_sec.height() {
        for c in 0..grid_sec.width() {
            let cell = grid_sec.get(r, c).unwrap();
            let g = grid_sec.resolve_grapheme(&cell.grapheme);
            for ch in g.chars() {
                assert!(
                    !('\x00'..='\x1f').contains(&ch)
                        && ch != '\x7f'
                        && !('\u{0080}'..='\u{009f}').contains(&ch)
                        && !matches!(
                            ch,
                            '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}'
                        ),
                    "unsanitized control/bidi char U+{:04X} at ({r},{c}) in {g:?}",
                    ch as u32
                );
            }
        }
    }
    let tc = &snap_sec.tab_close;
    assert_eq!(tabline_hit_test(&snap_sec.tabs, tc, 100, 1, 0), Some(t1));
    assert_eq!(tabline_hit_test(&snap_sec.tabs, tc, 100, 60, 0), Some(t2));
}

#[expect(dead_code, reason = "test includes binary module via #[path]")]
#[path = "../src/features/file_tree.rs"]
mod file_tree;
#[expect(dead_code, reason = "test includes binary module via #[path]")]
#[path = "../src/plugin.rs"]
mod plugin;

/// Reproducible bug (`T2.6`): `FileTree::render_into_grid` (`write_sanitized_chars`)
/// writes each character with `off += 1` without checking grapheme display width or
/// calling `grid.set_continuation`, overwriting the trailing half of 2-column wide
/// characters (emoji/CJK) in filenames with the following character.
#[test]
fn bug_wave2b_file_tree_wide_grapheme_cell_continuation() {
    use file_tree::FileTree;
    use ruvi_core::editor::FloatId;
    use ruvi_tui::ui::{CellGrid, UiTheme};

    let dir = tempdir().unwrap();
    fs::write(dir.path().join("🦀a.rs"), "").unwrap();

    let mut tree = FileTree::new(dir.path().to_path_buf(), FloatId(77), false);
    tree.open(None);

    let mut grid = CellGrid::new(80, 24);
    let theme = UiTheme::default();
    tree.render_into_grid(&mut grid, &theme);

    let mut found = None;
    for r in 0..grid.height() {
        for c in 0..grid.width() {
            if let Some(cell) = grid.get(r, c)
                && grid.resolve_grapheme(&cell.grapheme) == "🦀"
            {
                found = Some((r, c));
                break;
            }
        }
        if found.is_some() {
            break;
        }
    }

    let (row, crab_col) = found.expect("🦀 should be rendered in FileTree grid");
    let cont_cell = grid.get(row, crab_col + 1).expect("continuation cell");
    assert!(
        cont_cell.is_continuation,
        "cell immediately following 2-column '🦀' must be marked is_continuation, found {:?}",
        grid.resolve_grapheme(&cont_cell.grapheme)
    );
    let next_cell = grid.get(row, crab_col + 2).expect("following 'a' cell");
    assert_eq!(grid.resolve_grapheme(&next_cell.grapheme), "a");
}
