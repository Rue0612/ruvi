//! Regression tests for Arc-shared diff maps, lazy viewport-scoped inline
//! diffs, cache-miss retention, and coalesced per-edit invalidation.

use std::fmt::Write as _;
use std::sync::Arc;

use super::*;
use crate::coords::ByteIdx;
use crate::tx::{ChangeSet, Edit, Transaction, TxOrigin};

fn make_diff_editor(lines: usize, modified_every: usize) -> (EditorState, WindowId, WindowId) {
    let mut left = String::new();
    let mut right = String::new();
    for i in 0..lines {
        let _ = writeln!(left, "row {i:04} alpha value");
        if i % modified_every == 0 {
            let _ = writeln!(right, "row {i:04} omega value");
        } else {
            let _ = writeln!(right, "row {i:04} alpha value");
        }
        if i == 3 {
            let _ = writeln!(right, "extra inserted line a");
            let _ = writeln!(right, "extra inserted line b");
        }
    }

    let mut editor = EditorState::new();
    editor.open_text(&left, None);
    let left_win = editor.active_window_id();
    let right_win = editor.split_active(SplitAxis::Vertical, true);
    editor.open_text(&right, None);
    editor.enable_diff_pair(left_win, right_win);
    editor.sync_visible_viewports(100, 12, |_, _| 5);
    (editor, left_win, right_win)
}

#[test]
fn consecutive_render_snapshots_share_diff_arc_pointers() {
    let (editor, left_win, right_win) = make_diff_editor(80, 4);

    let snap1 = editor.render_snapshot("NORMAL", None, None);
    let snap2 = editor.render_snapshot("NORMAL", None, None);

    let l1 = snap1
        .windows
        .iter()
        .find(|w| w.window_id == left_win)
        .unwrap();
    let l2 = snap2
        .windows
        .iter()
        .find(|w| w.window_id == left_win)
        .unwrap();
    let r1 = snap1
        .windows
        .iter()
        .find(|w| w.window_id == right_win)
        .unwrap();
    let r2 = snap2
        .windows
        .iter()
        .find(|w| w.window_id == right_win)
        .unwrap();

    assert!(!l1.diff_highlights.is_empty());
    assert!(!l1.diff_filler_before.is_empty());
    assert!(Arc::ptr_eq(&l1.diff_highlights, &l2.diff_highlights));
    assert!(Arc::ptr_eq(&l1.diff_filler_before, &l2.diff_filler_before));
    assert!(Arc::ptr_eq(&r1.diff_highlights, &r2.diff_highlights));
    assert!(Arc::ptr_eq(&r1.diff_filler_before, &r2.diff_filler_before));

    // Mouse hit-testing filler queries also share the same Arc handle.
    let f1 = editor.window_diff_filler_before(left_win).unwrap();
    let f2 = editor.window_diff_filler_before(left_win).unwrap();
    assert!(Arc::ptr_eq(&f1, &f2));
    assert!(Arc::ptr_eq(&f1, &l1.diff_filler_before));
}

#[test]
fn diff_inline_is_computed_lazily_only_for_visible_modified_rows() {
    let (mut editor, left_win, right_win) = make_diff_editor(120, 4);

    let snap_top = editor.render_snapshot("NORMAL", None, None);
    let left_top = snap_top
        .windows
        .iter()
        .find(|w| w.window_id == left_win)
        .unwrap();
    let right_top = snap_top
        .windows
        .iter()
        .find(|w| w.window_id == right_win)
        .unwrap();

    // Row 0 is visible and modified; row 100 is offscreen and modified.
    assert_eq!(
        left_top.diff_highlights.get(&BufferRow(0)),
        Some(&DiffRowKind::Modified)
    );
    assert_eq!(
        left_top.diff_highlights.get(&BufferRow(100)),
        Some(&DiffRowKind::Modified)
    );
    let (expected_old, expected_new) =
        diff_inline_bytes("row 0000 alpha value", "row 0000 omega value");
    assert_eq!(left_top.diff_inline.get(&BufferRow(0)), Some(&expected_old));
    assert_eq!(
        right_top.diff_inline.get(&BufferRow(0)),
        Some(&expected_new)
    );
    assert!(
        !left_top.diff_inline.contains_key(&BufferRow(100)),
        "offscreen modified rows must not have inline diffs computed"
    );
    assert!(
        !right_top.diff_inline.contains_key(&BufferRow(102)),
        "offscreen modified rows must not have inline diffs computed"
    );
    // Every key in diff_inline must be within the visible row window.
    let visible = visible_buffer_rows(editor.window(left_win).unwrap(), left_top.rect.height);
    assert!(
        left_top
            .diff_inline
            .keys()
            .all(|row| visible.contains(&row.0))
    );

    // Scrolling down exposes row 100 and computes its inline diff on demand.
    editor.scroll_active_vertical(98);
    let snap_scrolled = editor.render_snapshot("NORMAL", None, None);
    let left_scrolled = snap_scrolled
        .windows
        .iter()
        .find(|w| w.window_id == left_win)
        .unwrap();
    let (expected_100_old, _) = diff_inline_bytes("row 0100 alpha value", "row 0100 omega value");
    assert_eq!(
        left_scrolled.diff_inline.get(&BufferRow(100)),
        Some(&expected_100_old)
    );
    assert!(!left_scrolled.diff_inline.contains_key(&BufferRow(0)));
}

#[test]
fn multiple_buffer_commits_coalesce_into_one_diff_recomputation() {
    let (mut editor, left_win, right_win) = make_diff_editor(60, 5);
    editor.diff_compute_count.set(0);

    // 10 consecutive commits in the active diff buffer before any viewport sync
    // should only mark the cache dirty without recomputing the diff.
    for _ in 0..10 {
        let rope = editor.active_buffer().rope().clone();
        let pos = rope.line_to_byte(1) + 4;
        let tx = Transaction::new(
            ChangeSet::single(Edit::new(ByteIdx(pos), ByteIdx(pos), "z"), &rope).unwrap(),
            None,
            None,
            None,
            TxOrigin::User,
        );
        editor.commit_active(tx).unwrap();
    }
    assert_eq!(
        editor.diff_compute_count.get(),
        0,
        "commits must invalidate without eagerly recomputing diff"
    );

    // Viewport sync triggers exactly one diff recomputation.
    editor.sync_visible_viewports(100, 12, |_, _| 5);
    assert_eq!(editor.diff_compute_count.get(), 1);

    // Subsequent render_snapshot calls reuse the cached diff without recomputing.
    let snap1 = editor.render_snapshot("NORMAL", None, None);
    let snap2 = editor.render_snapshot("NORMAL", None, None);
    assert_eq!(editor.diff_compute_count.get(), 1);
    let r1 = snap1
        .windows
        .iter()
        .find(|w| w.window_id == right_win)
        .unwrap();
    let r2 = snap2
        .windows
        .iter()
        .find(|w| w.window_id == right_win)
        .unwrap();
    assert!(Arc::ptr_eq(&r1.diff_highlights, &r2.diff_highlights));

    // Cache-miss immutable read (after an edit without sync_visible_viewports)
    // retains the computed cache so a second read does not recompute.
    let rope = editor.active_buffer().rope().clone();
    let pos = rope.line_to_byte(1) + 4;
    let tx = Transaction::new(
        ChangeSet::single(Edit::new(ByteIdx(pos), ByteIdx(pos), "q"), &rope).unwrap(),
        None,
        None,
        None,
        TxOrigin::User,
    );
    editor.commit_active(tx).unwrap();
    assert_eq!(editor.diff_compute_count.get(), 1);

    let miss_snap1 = editor.render_snapshot("NORMAL", None, None);
    assert_eq!(editor.diff_compute_count.get(), 2);
    let miss_snap2 = editor.render_snapshot("NORMAL", None, None);
    assert_eq!(
        editor.diff_compute_count.get(),
        2,
        "cache-miss read must retain computed diff"
    );
    let l1 = miss_snap1
        .windows
        .iter()
        .find(|w| w.window_id == left_win)
        .unwrap();
    let l2 = miss_snap2
        .windows
        .iter()
        .find(|w| w.window_id == left_win)
        .unwrap();
    assert!(Arc::ptr_eq(&l1.diff_highlights, &l2.diff_highlights));
}
