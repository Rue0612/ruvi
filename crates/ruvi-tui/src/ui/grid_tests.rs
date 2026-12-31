use super::*;

#[test]
fn grid_sanitizes_control_bytes_and_interns_long_graphemes() {
    let mut grid = CellGrid::new(10, 2);
    grid.set_cell(
        0,
        0,
        "\x1b[31m",
        Color::Reset,
        Color::Reset,
        None,
        CellModifiers::NONE,
    );
    assert_eq!(
        grid.resolve_grapheme(&grid.get(0, 0).unwrap().grapheme),
        "[31m"
    );

    grid.set_cell(
        0,
        1,
        "\x1b",
        Color::Reset,
        Color::Reset,
        None,
        CellModifiers::NONE,
    );
    assert_eq!(
        grid.resolve_grapheme(&grid.get(0, 1).unwrap().grapheme),
        " "
    );

    // Rare multi-codepoint grapheme cluster (family emoji + variation selectors)
    let long_grapheme = "👨\u{200D}👩\u{200D}👧\u{200D}👦\u{FE0F}extra";
    assert!(long_grapheme.len() > InlineText::CAPACITY);
    grid.set_cell(
        1,
        0,
        long_grapheme,
        Color::Rgb(255, 0, 0),
        Color::Reset,
        None,
        CellModifiers::BOLD,
    );
    assert_eq!(grid.interner().len(), 1);
    assert!(matches!(
        grid.get(1, 0).unwrap().grapheme,
        CellGrapheme::Interned(_)
    ));
    assert_eq!(
        grid.resolve_grapheme(&grid.get(1, 0).unwrap().grapheme),
        long_grapheme
    );

    // Interning the same rare grapheme again reuses the existing ID
    grid.set_cell(
        1,
        1,
        long_grapheme,
        Color::Reset,
        Color::Reset,
        None,
        CellModifiers::NONE,
    );
    assert_eq!(grid.interner().len(), 1);
}

#[test]
fn grid_repairs_split_wide_grapheme_pairs() {
    let mut grid = CellGrid::new(6, 1);
    grid.set_cell(
        0,
        1,
        "界",
        Color::Reset,
        Color::Reset,
        None,
        CellModifiers::NONE,
    );
    grid.set_continuation(0, 2, Color::Reset, Color::Reset, None, CellModifiers::NONE);

    // Overwriting the trailing continuation cell clears the orphaned lead cell.
    grid.set_cell_with_char(
        0,
        2,
        '│',
        Color::Reset,
        Color::Reset,
        None,
        CellModifiers::NONE,
    );
    assert_eq!(
        grid.resolve_grapheme(&grid.get(0, 1).unwrap().grapheme),
        " "
    );
    assert!(!grid.get(0, 1).unwrap().is_continuation);
    assert_eq!(
        grid.resolve_grapheme(&grid.get(0, 2).unwrap().grapheme),
        "│"
    );
    assert!(!grid.get(0, 2).unwrap().is_continuation);

    // Overwriting the lead cell clears the orphaned continuation cell.
    grid.set_cell(
        0,
        3,
        "🦀",
        Color::Reset,
        Color::Reset,
        None,
        CellModifiers::NONE,
    );
    grid.set_continuation(0, 4, Color::Reset, Color::Reset, None, CellModifiers::NONE);
    grid.set_cell_with_char(
        0,
        3,
        'x',
        Color::Reset,
        Color::Reset,
        None,
        CellModifiers::NONE,
    );
    assert_eq!(
        grid.resolve_grapheme(&grid.get(0, 3).unwrap().grapheme),
        "x"
    );
    assert_eq!(
        grid.resolve_grapheme(&grid.get(0, 4).unwrap().grapheme),
        " "
    );
    assert!(!grid.get(0, 4).unwrap().is_continuation);
}

#[test]
fn write_text_clips_ascii_at_max_cols_and_grid_bounds() {
    let style = CellStyle::new(
        Color::Rgb(10, 20, 30),
        Color::Rgb(40, 50, 60),
        CellModifiers::BOLD,
    );
    let mut grid = CellGrid::new(8, 2);

    let used = grid.write_text(0, 1, 4, "abcdef", style);
    assert_eq!(used, 4);
    assert_eq!(grid.row_raw_text(0), " abcd   ");
    assert_eq!(grid.get(0, 1).unwrap().fg, style.fg);
    assert_eq!(grid.get(0, 1).unwrap().bg, style.bg);
    assert_eq!(grid.get(0, 1).unwrap().modifiers, style.modifiers);

    // Clips against grid.width() even when max_cols is larger.
    let used = grid.write_text(1, 5, 10, "uvwxyz", style);
    assert_eq!(used, 3);
    assert_eq!(grid.row_raw_text(1), "     uvw");

    // Out-of-bounds row/col and zero budget write nothing.
    assert_eq!(grid.write_text(2, 0, 5, "nope", style), 0);
    assert_eq!(grid.write_text(0, 8, 5, "nope", style), 0);
    assert_eq!(grid.write_text(0, 0, 0, "nope", style), 0);
}

#[test]
fn write_text_marks_width_two_continuation_cells_and_never_splits_wide_chars() {
    let style = CellStyle::new(Color::Rgb(1, 2, 3), Color::Reset, CellModifiers::NONE);
    let mut grid = CellGrid::new(5, 2);

    // "a界b" takes 1 + 2 + 1 = 4 columns.
    let used = grid.write_text(0, 0, 5, "a界b", style);
    assert_eq!(used, 4);
    assert_eq!(grid.row_text(0), "a界b");
    assert!(!grid.get(0, 1).unwrap().is_continuation);
    assert_eq!(
        grid.resolve_grapheme(&grid.get(0, 1).unwrap().grapheme),
        "界"
    );
    assert!(grid.get(0, 2).unwrap().is_continuation);
    assert_eq!(grid.get(0, 2).unwrap().fg, style.fg);

    // Only 3 columns fit: "a" (1) + "界" (2) = 3; second "界" cannot split.
    let used = grid.write_text(1, 0, 4, "a界界", style);
    assert_eq!(used, 3);
    assert_eq!(grid.row_text(1), "a界");
    assert!(!grid.get(1, 3).unwrap().is_continuation);
    assert_eq!(
        grid.resolve_grapheme(&grid.get(1, 3).unwrap().grapheme),
        " "
    );
}

#[test]
fn write_text_skips_zero_width_graphemes() {
    let style = CellStyle::default();
    let mut grid = CellGrid::new(12, 2);
    // Low-level write_sanitized skips any zero-width grapheme without advancing columns.
    let used = grid.write_sanitized(0, 0, 12, "\u{0301}ab", style);
    assert_eq!(used, 2);
    assert_eq!(grid.row_text(0), "ab");

    // Public write_text runs sanitize_text first, making standalone zero-width marks visible.
    let used = grid.write_text(1, 0, 12, "\u{0301}ab", style);
    assert_eq!(used, 10);
    assert_eq!(grid.row_text(1), "<U+0301>ab");
}

#[test]
fn write_text_sanitizes_control_characters_and_tabs() {
    let style = CellStyle::default();
    let mut grid = CellGrid::new(20, 2);

    let used = grid.write_text(0, 0, 20, "\x1b[31mhi", style);
    assert_eq!(used, 14);
    assert_eq!(grid.row_text(0), "<U+001B>[31mhi");

    let used = grid.write_text(1, 0, 20, "a\tb\u{202E}c", style);
    assert_eq!(used, 12);
    assert_eq!(grid.row_text(1), "a b<U+202E>c");
}

#[test]
fn write_text_truncated_appends_ellipsis_and_handles_wide_chars() {
    let style = CellStyle::new(Color::Rgb(9, 8, 7), Color::Reset, CellModifiers::ITALIC);
    let mut grid = CellGrid::new(10, 4);

    // Exact fit writes without ellipsis.
    assert_eq!(grid.write_text_truncated(0, 0, 5, "hello", style), 5);
    assert_eq!(grid.row_text(0), "hello");

    // Overflow reserves 1 column for ellipsis.
    assert_eq!(grid.write_text_truncated(1, 0, 5, "hello world", style), 5);
    assert_eq!(grid.row_text(1), "hell…");
    assert_eq!(grid.get(1, 4).unwrap().modifiers, style.modifiers);

    // Wide CJK chars: "界界" (width 4) in 3 cols -> "界…" (width 3) with continuation.
    assert_eq!(grid.write_text_truncated(2, 0, 3, "界界", style), 3);
    assert_eq!(grid.row_text(2), "界…");
    assert!(grid.get(2, 1).unwrap().is_continuation);
    assert!(!grid.get(2, 2).unwrap().is_continuation);

    // Sanitized control sequence overflows and truncates cleanly within bounds.
    assert_eq!(grid.write_text_truncated(3, 0, 8, "\x1b[31mhi", style), 8);
    assert_eq!(grid.row_text(3), "<U+001B…");
}
