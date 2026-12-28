//! Tests of [`super::DisplayMap`].

use proptest::prelude::*;

use super::*;
use crate::buffer::Buffer;
use crate::editor::EditorState;
use crate::tx::{ChangeSet, Edit, Transaction, TxOrigin};

#[test]
fn narrow_viewport_cjk_emoji_terminates_and_places_one_grapheme() {
    let rope = Rope::from_str("    🦀界a\n");
    let mut dm = DisplayMap::new();

    // Width 1 with 2-col emoji and CJK chars must still terminate cleanly
    dm.rebuild(&rope, 1, true, true, 8);
    // Line 0 ("    🦀界a"): 4 spaces + 🦀 + 界 + a = 7 visual rows, line 1 ("") = 1 row -> 8 total
    assert_eq!(dm.visual_line_count(), 8);
    for vidx in 0..dm.visual_line_count() {
        let entry = dm.visual_row(VisualRow(vidx)).unwrap();
        assert_eq!(entry.breakindent_cols, 0);
    }

    // Width 2: breakindent still clamped < (2 - 1) = 1 -> 0
    dm.rebuild(&rope, 2, true, true, 8);
    for vidx in 0..dm.visual_line_count() {
        let entry = dm.visual_row(VisualRow(vidx)).unwrap();
        assert!(entry.breakindent_cols < 1);
    }
}

#[test]
fn breakindent_and_tabstop_mapping() {
    let rope = Rope::from_str("\tabcdefghij");
    let mut dm = DisplayMap::new();
    // tabstop = 4 -> '\t' is 4 cols, indent is 4 cols, width = 10 (< 9 max_indent = 8)
    dm.rebuild(&rope, 10, true, true, 4);
    assert_eq!(dm.visual_line_count(), 2);

    let r0 = dm.visual_row(VisualRow(0)).unwrap();
    assert_eq!(r0.breakindent_cols, 0);
    assert!(!r0.is_continuation);
    assert_eq!(r0.byte_range, 0..7); // '\t' (4) + "abcdef" (6) = 10

    let r1 = dm.visual_row(VisualRow(1)).unwrap();
    assert_eq!(r1.breakindent_cols, 4);
    assert!(r1.is_continuation);
    assert_eq!(r1.byte_range, 7..11); // indent (4) + "ghij" (4) = 8

    // 'g' at byte 7 maps to visual row 1, col 4 (after breakindent)
    assert_eq!(
        dm.buffer_to_visual(BufferRow(0), 7, &rope),
        VisualPoint::new(VisualRow(1), DisplayCol(4))
    );
    assert_eq!(
        dm.visual_to_buffer(VisualRow(1), DisplayCol(4), &rope),
        BufferPoint::new(BufferRow(0), 7)
    );
}

#[test]
fn nowrap_single_visual_row_per_buffer_row() {
    let rope = Rope::from_str("hello world\nsecond line");
    let mut dm = DisplayMap::new();
    dm.rebuild(&rope, 4, false, true, 8);
    assert_eq!(dm.visual_line_count(), 2);
    assert_eq!(dm.visual_row(VisualRow(0)).unwrap().display_width, 11);
    assert_eq!(dm.visual_row(VisualRow(1)).unwrap().display_width, 11);
}

proptest! {
    #[test]
    fn prop_display_map_invariants(
        text in "([a-z \t🦀界]{0,24}\n?){1,5}",
        width in 0u16..40,
        wrap in any::<bool>(),
        breakindent in any::<bool>(),
        tabstop in 1u8..12,
        vcol in 0usize..50,
    ) {
        let rope = Rope::from_str(&text);
        let mut dm = DisplayMap::new();
        dm.rebuild(&rope, width, wrap, breakindent, tabstop);

        let effective_width = usize::from(width).max(1);
        prop_assert!(dm.visual_line_count() >= rope.len_lines());

        for vidx in 0..dm.visual_line_count() {
            let entry = dm.visual_row(VisualRow(vidx)).unwrap();
            let line_cow = line_content_str(rope.line(entry.buffer_row.0));
            let line = line_cow.as_ref();

            // Byte range is valid and char-boundary aligned
            prop_assert!(entry.byte_range.start <= entry.byte_range.end);
            prop_assert!(entry.byte_range.end <= line.len());
            prop_assert!(line.is_char_boundary(entry.byte_range.start));
            prop_assert!(line.is_char_boundary(entry.byte_range.end));

            // Continuation indent strictly < viewport_width.saturating_sub(1) when width >= 2
            if effective_width >= 2 {
                prop_assert!(entry.breakindent_cols < effective_width.saturating_sub(1));
            } else {
                prop_assert_eq!(entry.breakindent_cols, 0);
            }

            // Non-empty line segment always contains at least 1 grapheme
            if !line.is_empty() {
                prop_assert!(!entry.byte_range.is_empty());
            }

            // visual_to_buffer -> buffer_to_visual stays on the same visual row
            let bp = dm.visual_to_buffer(VisualRow(vidx), DisplayCol(vcol), &rope);
            let vp = dm.buffer_to_visual(bp.row, bp.byte_col, &rope);
            prop_assert_eq!(vp.row, VisualRow(vidx));
        }

        // Every char boundary on every buffer row maps to a valid visual point
        for row_idx in 0..rope.len_lines() {
            let line_cow = line_content_str(rope.line(row_idx));
            let line = line_cow.as_ref();
            for (b_idx, _) in line.char_indices() {
                let vp = dm.buffer_to_visual(BufferRow(row_idx), b_idx, &rope);
                prop_assert!(vp.row.0 < dm.visual_line_count());
                prop_assert_eq!(dm.visual_row(vp.row).unwrap().buffer_row, BufferRow(row_idx));
            }
        }
    }
}

proptest! {
    #[test]
    fn prop_rebuilding_changed_rows_matches_a_full_rebuild(
        text in "([a-z \t\r界]{0,12}\n?){1,8}",
        edits in proptest::collection::vec(
            (0usize..200, 0usize..6, "([a-z \r界]{0,6}\n?){0,2}"),
            1..6,
        ),
        width in 1u16..16,
        wrap in any::<bool>(),
    ) {
        let mut rope = Rope::from_str(&text);
        let mut dm = DisplayMap::new();
        dm.rebuild(&rope, width, wrap, true, 4);
        for (at, del, insert) in edits {
            let len = rope.len_chars();
            let start = at.min(len);
            let end = (start + del).min(len);
            rope.remove(start..end);
            rope.insert(start, &insert);
            dm.rebuild(&rope, width, wrap, true, 4);
            let mut full = DisplayMap::new();
            full.rebuild(&rope, width, wrap, true, 4);
            prop_assert_eq!(&dm.rows, &full.rows);
            prop_assert_eq!(&dm.line_to_first_vrow, &full.line_to_first_vrow);
        }
    }
}

proptest! {
    #[test]
    fn prop_rebuild_with_edits_and_folds_matches_full_rebuild(
        text in "([a-z \t\r界]{0,12}\n?){2,14}",
        initial_folds in proptest::collection::vec((0usize..16, 0usize..16), 0..6),
        steps in proptest::collection::vec(
            (
                0usize..300,
                0usize..10,
                "([a-z \r界]{0,8}\n?){0,3}",
                proptest::collection::vec((0usize..16, 0usize..16), 0..6),
            ),
            1..6,
        ),
        width in 1u16..16,
        wrap in any::<bool>(),
        breakindent in any::<bool>(),
        tabstop in 1u8..8,
    ) {
        let mut buf = Buffer::from_text(&text);
        let mut dm = DisplayMap::new();
        let to_regions = |raw: &[(usize, usize)]| -> Vec<FoldRegion> {
            raw.iter().map(|&(s, e)| fold(s, e)).collect()
        };

        dm.set_folds(to_regions(&initial_folds));
        dm.rebuild(buf.rope(), width, wrap, breakindent, tabstop);

        for (at, del, insert, next_folds) in steps {
            let len_chars = buf.rope().len_chars();
            let start_char = at.min(len_chars);
            let end_char = (start_char + del).min(len_chars);
            let start_byte = buf.rope().char_to_byte(start_char);
            let end_byte = buf.rope().char_to_byte(end_char);
            let tx = Transaction::new(
                ChangeSet::single(
                    Edit::new(ByteIdx(start_byte), ByteIdx(end_byte), insert),
                    buf.rope(),
                )
                .unwrap(),
                None,
                None,
                None,
                TxOrigin::User,
            );
            let input_edits = buf.commit(tx).unwrap();

            reset_byte_scan_calls();
            let regions = to_regions(&next_folds);
            dm.set_folds(regions.clone());
            dm.rebuild_with_edits(buf.rope(), &input_edits, width, wrap, breakindent, tabstop);
            prop_assert_eq!(byte_scan_calls(), 0);

            let mut full = DisplayMap::new();
            full.set_folds(regions);
            full.rebuild(buf.rope(), width, wrap, breakindent, tabstop);
            prop_assert_eq!(&dm.rows, &full.rows);
            prop_assert_eq!(&dm.line_to_first_vrow, &full.line_to_first_vrow);
        }
    }
}

proptest! {
    #[test]
    fn prop_ascii_lines_split_like_unicode_segmentation(line in "[\\x00-\\x09\\x0b\\x0c\\x0e-\\x7f]{0,40}") {
        let fast: Vec<_> = line_graphemes(&line).collect();
        let full: Vec<_> = line.grapheme_indices(true).collect();
        prop_assert_eq!(fast, full);
    }
}

proptest! {
    #[test]
    fn prop_printable_ascii_fast_path_matches_grapheme_layout(
        line in "[ -~]{1,60}",
        width in 0u16..30,
        wrap in any::<bool>(),
        breakindent in any::<bool>(),
    ) {
        let effective_width = usize::from(width).max(1);
        let layout = LineLayout {
            ts: 4,
            wrap,
            breakindent,
            effective_width,
            max_indent: effective_width.saturating_sub(2),
        };
        let (mut fast, mut slow) = (Vec::new(), Vec::new());
        DisplayMap::layout_printable_ascii(&line, 3, layout, &mut fast);
        DisplayMap::layout_graphemes(&line, 3, layout, (0, &[]), &mut slow);
        prop_assert_eq!(fast, slow);
    }
}

#[test]
fn common_prefix_and_suffix_cross_chunks() {
    let a = Rope::from_str(&"abc\n".repeat(2000));
    let mut b = a.clone();
    b.insert(4000, "X");
    assert_eq!(common_prefix_bytes(&a, &b), 4000);
    assert_eq!(common_suffix_bytes(&a, &b), 4000);
    assert_eq!(common_prefix_bytes(&a, &a), 8000);
    assert_eq!(common_suffix_bytes(&a, &Rope::new()), 0);
}

fn fold(start: usize, end: usize) -> FoldRegion {
    FoldRegion {
        start_row: BufferRow(start),
        end_row: BufferRow(end),
        text: crate::foldtext::FoldText::default(),
    }
}

#[test]
fn closed_folds_collapse_to_one_visual_row() {
    let rope = Rope::from_str("a\nb\nc\nd\ne\nf\n");
    let mut dm = DisplayMap::new();
    // Nested fold 2..=3 is hidden by the outer closed fold 1..=4.
    dm.set_folds(vec![fold(2, 3), fold(1, 4)]);
    dm.rebuild(&rope, 80, true, true, 8);
    // rows: a, [fold b..e], f, "" (trailing empty line)
    assert_eq!(dm.visual_line_count(), 4);
    let entry = dm.visual_row(VisualRow(1)).unwrap();
    assert_eq!(entry.buffer_row, BufferRow(1));
    assert_eq!(entry.fold_end, Some(BufferRow(4)));
    for row in 1..=4 {
        assert_eq!(
            dm.visual_rows_for_buffer_row(BufferRow(row)),
            1..2,
            "row {row}"
        );
        assert_eq!(
            dm.closed_fold_at(BufferRow(row)),
            Some((BufferRow(1), BufferRow(4)))
        );
        let vp = dm.buffer_to_visual(BufferRow(row), 0, &rope);
        assert_eq!((vp.row, vp.col), (VisualRow(1), DisplayCol(0)));
    }
    assert_eq!(dm.closed_fold_at(BufferRow(5)), None);
    assert_eq!(
        dm.visual_row(VisualRow(2)).unwrap().buffer_row,
        BufferRow(5)
    );
    assert_eq!(
        dm.visual_to_buffer(VisualRow(1), DisplayCol(3), &rope).row,
        BufferRow(1)
    );
}

#[test]
fn folds_past_the_end_are_clamped_and_empty_ones_ignored() {
    let rope = Rope::from_str("a\nb\nc");
    let mut dm = DisplayMap::new();
    dm.set_folds(vec![fold(1, 99), fold(0, 0)]);
    dm.rebuild(&rope, 80, false, false, 8);
    assert_eq!(dm.visual_line_count(), 2);
    assert_eq!(
        dm.visual_row(VisualRow(1)).unwrap().fold_end,
        Some(BufferRow(2))
    );
}

#[test]
fn editor_edits_skip_byte_scans_with_and_without_folds() {
    let mut editor = EditorState::new();
    let text = "line 0\nline 1\nline 2\nline 3\nline 4\nline 5\nline 6\n";
    let id = editor.open_text(text, None);
    editor.switch_buffer(id);
    editor.close_fold_range(4, 6);
    assert_eq!(editor.closed_folds(), [(4, 6)]);

    reset_byte_scan_calls();

    // Insert a line above the fold: folds shift immediately, zero byte scans.
    let rope = editor.active_buffer().rope().clone();
    let tx = Transaction::new(
        ChangeSet::single(Edit::new(ByteIdx(0), ByteIdx(0), "new\n"), &rope).unwrap(),
        None,
        None,
        None,
        TxOrigin::User,
    );
    editor.commit_active(tx).unwrap();
    assert_eq!(byte_scan_calls(), 0);
    assert_eq!(editor.closed_folds(), [(5, 7)]);

    // Undo and redo also keep folds shifted with zero byte scans.
    editor.undo_active().unwrap();
    assert_eq!(byte_scan_calls(), 0);
    assert_eq!(editor.closed_folds(), [(4, 6)]);

    editor.redo_active().unwrap();
    assert_eq!(byte_scan_calls(), 0);
    assert_eq!(editor.closed_folds(), [(5, 7)]);
}

#[test]
fn reload_from_disk_clears_closed_folds_and_rebuilds_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sample.txt");
    std::fs::write(&path, "a\nb\nc\nd\ne\n").unwrap();

    let mut editor = EditorState::new();
    let id = editor.open_file(&path).unwrap();
    editor.close_fold_range(1, 3);
    assert_eq!(editor.closed_folds(), [(1, 3)]);

    std::fs::write(&path, "x\ny\n").unwrap();
    reset_byte_scan_calls();
    assert!(editor.reload_buffer_from_disk(id).unwrap());
    assert_eq!(byte_scan_calls(), 0);
    assert_eq!(editor.closed_folds(), []);
    assert_eq!(
        editor.active_window().display_map().visual_line_count(),
        editor.active_buffer().len_lines()
    );
}
