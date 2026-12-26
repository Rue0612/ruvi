#![forbid(unsafe_code)]
//! Comprehensive contract and regression tests for Wave 2A (`M2A-core`).

use std::fmt::Write as _;
use std::fs;

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::{BufferPoint, BufferRow, ByteIdx, CharIdx, VisualRow};
use ruvi_core::diff::DiffRowKind;
use ruvi_core::editor::{
    Clipboard, ClipboardError, EditorState, MemoryClipboard, QfWindowKind, VisualSelectionKind,
    VisualSelectionSnapshot, WindowId, WindowOptions,
};
use ruvi_core::layout::{
    JumpEntry, JumpList, LayoutError, LayoutNode, NavDirection, Rect, SplitAxis,
};
use ruvi_core::quickfix::{DiagSeverity, LocationList, QuickfixEntry, QuickfixList};
use ruvi_core::registers::{RegisterEntry, RegisterKind, RegisterName, RegisterStore};
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};
use tempfile::tempdir;

struct FailingClipboard;

impl Clipboard for FailingClipboard {
    fn get_text(&mut self) -> Result<String, ClipboardError> {
        Err(ClipboardError::Failed("mock read failure".to_owned()))
    }

    fn set_text(&mut self, _text: &str) -> Result<(), ClipboardError> {
        Err(ClipboardError::Failed("mock write failure".to_owned()))
    }
}

#[test]
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
fn registers_named_append_unnamed_normalization_writable_and_clipboard_failure() {
    let mut store = RegisterStore::new();
    let mut cb = MemoryClipboard::new();
    store.set_unnamedplus(true);

    // 1. Explicit ""y normalizes to unnamed (writes both "" and "0)
    let e0 = RegisterEntry {
        text: "zero".to_owned(),
        kind: RegisterKind::Charwise,
        block_width: None,
    };
    store.write_yank(Some(RegisterName::Unnamed), e0.clone(), &mut cb);
    assert_eq!(store.get(RegisterName::Unnamed), Some(&e0));
    assert_eq!(store.get(RegisterName::Numbered(0)), Some(&e0));

    // 2. "ay does not overwrite "0; "Ay appends, updates "" and clipboard with FULL merged entry
    let ea1 = RegisterEntry {
        text: "first".to_owned(),
        kind: RegisterKind::Charwise,
        block_width: None,
    };
    store.write_yank(Some(RegisterName::Named('a')), ea1, &mut cb);
    assert_eq!(store.get(RegisterName::Numbered(0)), Some(&e0));

    let ea2 = RegisterEntry {
        text: " second".to_owned(),
        kind: RegisterKind::Charwise,
        block_width: None,
    };
    store.write_yank(Some(RegisterName::NamedAppend('A')), ea2, &mut cb);

    let merged_char = RegisterEntry {
        text: "first second".to_owned(),
        kind: RegisterKind::Charwise,
        block_width: None,
    };
    assert_eq!(store.get(RegisterName::Named('a')), Some(&merged_char));
    assert_eq!(store.get(RegisterName::Unnamed), Some(&merged_char));
    assert_eq!(store.get(RegisterName::Numbered(0)), Some(&e0));
    assert_eq!(cb.get_text().unwrap(), "first second");

    // 3. Appending Linewise inserts separating newline when needed
    let line_entry = RegisterEntry {
        text: "third\n".to_owned(),
        kind: RegisterKind::Linewise,
        block_width: None,
    };
    store.write_delete(
        Some(RegisterName::NamedAppend('A')),
        line_entry,
        true,
        &mut cb,
    );
    let merged_line = RegisterEntry {
        text: "first second\nthird\n".to_owned(),
        kind: RegisterKind::Linewise,
        block_width: None,
    };
    assert_eq!(store.get(RegisterName::Named('a')), Some(&merged_line));
    assert_eq!(store.get(RegisterName::Unnamed), Some(&merged_line));
    assert_eq!(cb.get_text().unwrap(), "first second\nthird\n");

    // 4. Explicit ""d normalizes to unnamed delete ("1..9 or "-)
    let del_small = RegisterEntry {
        text: "x".to_owned(),
        kind: RegisterKind::Charwise,
        block_width: None,
    };
    store.write_delete(
        Some(RegisterName::Unnamed),
        del_small.clone(),
        false,
        &mut cb,
    );
    assert_eq!(store.get(RegisterName::SmallDelete), Some(&del_small));

    let del_line = RegisterEntry {
        text: "deleted line\n".to_owned(),
        kind: RegisterKind::Linewise,
        block_width: None,
    };
    store.write_delete(Some(RegisterName::Unnamed), del_line.clone(), true, &mut cb);
    assert_eq!(store.get(RegisterName::Numbered(1)), Some(&del_line));

    // 5. Read-only registers reject writes
    assert!(!RegisterName::CurrentFile.is_writable());
    assert!(!RegisterName::AlternateFile.is_writable());
    assert!(!RegisterName::LastSearch.is_writable());
    assert!(!RegisterName::LastExCommand.is_writable());
    assert!(!RegisterName::LastInserted.is_writable());
    assert!(RegisterName::Named('b').is_writable());
    assert!(RegisterName::NamedAppend('B').is_writable());

    store.write_yank(
        Some(RegisterName::CurrentFile),
        RegisterEntry {
            text: "ignored".to_owned(),
            kind: RegisterKind::Charwise,
            block_width: None,
        },
        &mut cb,
    );
    assert_eq!(store.get(RegisterName::Unnamed), Some(&del_line));

    // 6. ClipboardError::Failed does not panic or corrupt local register writes
    let mut failing_cb = FailingClipboard;
    let ok_entry = RegisterEntry {
        text: "resilient".to_owned(),
        kind: RegisterKind::Charwise,
        block_width: None,
    };
    store.write_yank(
        Some(RegisterName::Named('c')),
        ok_entry.clone(),
        &mut failing_cb,
    );
    assert_eq!(store.get(RegisterName::Named('c')), Some(&ok_entry));
    assert_eq!(store.get(RegisterName::Unnamed), Some(&ok_entry));
}

#[test]
fn layout_tree_split_close_only_navigate_cycle_resize_equalize_and_tiny_area() {
    let w1 = WindowId(1);
    let w2 = WindowId(2);
    let w3 = WindowId(3);
    let mut root = LayoutNode::Leaf(w1);

    assert_eq!(
        root.close_window(w1),
        Err(LayoutError::CannotCloseLastWindow)
    );
    assert!(root.contains_window(w1));
    assert!(!root.contains_window(w2));

    // Vertical split w1 -> (w1 | w2)
    assert!(root.split_window(w1, w2, SplitAxis::Vertical, true));
    // Horizontal split w2 -> (w1 | (w2 / w3))
    assert!(root.split_window(w2, w3, SplitAxis::Horizontal, true));
    assert_eq!(root.window_ids(), vec![w1, w2, w3]);

    let area = Rect {
        row: 0,
        col: 0,
        width: 81,
        height: 25,
    };
    assert_eq!(root.navigate(w1, NavDirection::Right, area), Some(w2));
    assert_eq!(root.navigate(w2, NavDirection::Down, area), Some(w3));
    assert_eq!(root.navigate(w3, NavDirection::Up, area), Some(w2));
    assert_eq!(root.navigate(w3, NavDirection::Left, area), Some(w1));

    // Cycle forward & backward
    assert_eq!(root.cycle_window(w1, true), Some(w2));
    assert_eq!(root.cycle_window(w2, true), Some(w3));
    assert_eq!(root.cycle_window(w3, true), Some(w1));
    assert_eq!(root.cycle_window(w1, false), Some(w3));

    // Resize w3 vertically (growing w3 shrinks w2 above it; nearest Horizontal split)
    assert!(root.resize_split(w3, SplitAxis::Horizontal, 100));
    // Resize w3 horizontally (nearest Vertical ancestor splits w1 | (w2/w3); w3 is in second)
    assert!(root.resize_split(w3, SplitAxis::Vertical, 100));
    let (rects_resized, _) = root.compute_layout_for_active(area, w3);
    let r1 = rects_resized
        .iter()
        .find(|r| r.window_id == w1)
        .unwrap()
        .rect;
    let r3 = rects_resized
        .iter()
        .find(|r| r.window_id == w3)
        .unwrap()
        .rect;
    assert!(r1.width < 40);
    assert!(r3.height > 12);

    // Equalize restores 500/500
    root.equalize();
    let (rects_eq, _) = root.compute_layout_for_active(area, w3);
    let r1_eq = rects_eq.iter().find(|r| r.window_id == w1).unwrap().rect;
    let r2_eq = rects_eq.iter().find(|r| r.window_id == w2).unwrap().rect;
    let r3_eq = rects_eq.iter().find(|r| r.window_id == w3).unwrap().rect;
    assert_eq!(r1_eq.width, 40);
    assert_eq!(r2_eq.height, 12);
    assert_eq!(r3_eq.height, 12);

    // Tiny terminal keeps active window visible even when width < 3 / height < 3
    let tiny = Rect {
        row: 0,
        col: 0,
        width: 2,
        height: 2,
    };
    let (tiny_rects, tiny_divs) = root.compute_layout_for_active(tiny, w3);
    assert_eq!(tiny_rects.len(), 1);
    assert_eq!(tiny_rects[0].window_id, w3);
    assert_eq!(tiny_divs, [] as [_; 0]);

    // Close w2 -> returns w3; then only_window(w3) collapses to Leaf(w3)
    assert_eq!(root.close_window(w2), Ok(w3));
    assert_eq!(root.only_window(w3), vec![w1]);
    assert_eq!(root, LayoutNode::Leaf(w3));
}

#[test]
fn jumplist_skips_duplicate_tail_and_preserves_forward_history() {
    let mut jl = JumpList::new();
    let a = JumpEntry {
        buffer_id: ruvi_core::editor::BufferId(1),
        path: None,
        row: BufferRow(0),
        byte_col: 0,
    };
    let b = JumpEntry {
        buffer_id: ruvi_core::editor::BufferId(1),
        path: None,
        row: BufferRow(20),
        byte_col: 3,
    };
    let c = JumpEntry {
        buffer_id: ruvi_core::editor::BufferId(1),
        path: None,
        row: BufferRow(40),
        byte_col: 1,
    };

    jl.push(a.clone());
    jl.push(b.clone());
    // Duplicate-tail: cursor == len (2) and last == b, jump_back(b) must return a, not b!
    assert_eq!(jl.jump_back(b.clone()), Some(a.clone()));
    assert_eq!(jl.jump_forward(), Some(b.clone()));

    // Jump from b to c (caller calls push(b) before moving to c)
    jl.push(b.clone());
    assert_eq!(jl.jump_back(c.clone()), Some(b.clone()));
    assert_eq!(jl.jump_back(b.clone()), Some(a));
    assert_eq!(jl.jump_back(c.clone()), None);
    assert_eq!(jl.jump_forward(), Some(b));
    assert_eq!(jl.jump_forward(), Some(c));
    assert_eq!(jl.jump_forward(), None);
}

#[test]
fn quickfix_and_location_list_push_first_last_prev_next() {
    let mut qf: LocationList = QuickfixList::new();
    assert!(qf.is_empty());
    assert_eq!(qf.first(), None);
    assert_eq!(qf.last(), None);

    for i in 0..3 {
        qf.push(QuickfixEntry {
            path: format!("f{i}.rs").into(),
            buffer_id: None,
            row: BufferRow(i),
            col: i,
            text: format!("err {i}"),
            severity: DiagSeverity::Error,
        });
    }
    assert_eq!(qf.len(), 3);
    assert_eq!(qf.first().unwrap().row, BufferRow(0));
    assert_eq!(qf.next().unwrap().row, BufferRow(1));
    assert_eq!(qf.last().unwrap().row, BufferRow(2));
    assert_eq!(qf.prev().unwrap().row, BufferRow(1));
}

#[test]
fn buffer_marks_shift_and_restore_across_undo_redo_and_changelist_coalesces() {
    let mut buf = Buffer::from_text("first line\nsecond line\nthird line\n");
    assert!(!buf.set_mark('Z', BufferPoint::new(BufferRow(0), 0)));
    assert!(buf.set_mark('a', BufferPoint::new(BufferRow(1), 2)));
    assert!(buf.set_mark('b', BufferPoint::new(BufferRow(2), 4)));

    // Delete first line ("first line\n", 11 bytes)
    let cs1 = ChangeSet::single(Edit::new(ByteIdx(0), ByteIdx(11), ""), buf.rope()).unwrap();
    let tx1 = Transaction::new(
        cs1,
        Some(CharIdx(0)),
        Some(CharIdx(0)),
        None,
        TxOrigin::User,
    );
    buf.commit(tx1).unwrap();

    // Mark 'a moved from row 1 to row 0, col 2; mark 'b moved from row 2 to row 1, col 4
    assert_eq!(buf.mark('a'), Some(BufferPoint::new(BufferRow(0), 2)));
    assert_eq!(buf.mark('b'), Some(BufferPoint::new(BufferRow(1), 4)));
    assert_eq!(buf.mark('.'), Some(BufferPoint::new(BufferRow(0), 0)));
    assert_eq!(buf.mark('['), Some(BufferPoint::new(BufferRow(0), 0)));
    assert_eq!(buf.mark(']'), Some(BufferPoint::new(BufferRow(0), 0)));

    // Delete line containing mark 'a ("second line\n", 12 bytes)
    let cs2 = ChangeSet::single(Edit::new(ByteIdx(0), ByteIdx(12), ""), buf.rope()).unwrap();
    let tx2 = Transaction::new(
        cs2,
        Some(CharIdx(0)),
        Some(CharIdx(0)),
        None,
        TxOrigin::User,
    );
    buf.commit(tx2).unwrap();

    // Undo second edit restores 'a to row 0 col 2 and 'b to row 1 col 4
    buf.undo().unwrap().unwrap();
    assert_eq!(buf.mark('a'), Some(BufferPoint::new(BufferRow(0), 2)));
    assert_eq!(buf.mark('b'), Some(BufferPoint::new(BufferRow(1), 4)));

    // Undo first edit restores 'a to row 1 col 2 and 'b to row 2 col 4
    buf.undo().unwrap().unwrap();
    assert_eq!(buf.mark('a'), Some(BufferPoint::new(BufferRow(1), 2)));
    assert_eq!(buf.mark('b'), Some(BufferPoint::new(BufferRow(2), 4)));

    // Redo first edit shifts 'a back to row 0 col 2
    buf.redo().unwrap().unwrap();
    assert_eq!(buf.mark('a'), Some(BufferPoint::new(BufferRow(0), 2)));

    // Coalescing InsertGroup at a new offset adds only 1 entry to changelist across multiple keystrokes
    let before_changes = buf.changelist().len();
    let gid = buf.next_undo_group_id();
    let start_offset = 3;
    for (idx, ch) in ["A", "B", "C"].into_iter().enumerate() {
        let pos = start_offset + idx;
        let cs = ChangeSet::single(Edit::new(ByteIdx(pos), ByteIdx(pos), ch), buf.rope()).unwrap();
        let tx = Transaction::new(
            cs,
            Some(CharIdx(pos)),
            Some(CharIdx(pos + 1)),
            Some(gid),
            TxOrigin::InsertGroup,
        );
        buf.commit(tx).unwrap();
    }
    assert_eq!(buf.changelist().len(), before_changes + 1);
    assert_eq!(buf.mark('['), Some(BufferPoint::new(BufferRow(0), 3)));
    assert_eq!(buf.mark(']'), Some(BufferPoint::new(BufferRow(0), 5)));
    assert_eq!(buf.mark('.'), Some(BufferPoint::new(BufferRow(0), 5)));
}

#[test]
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
fn editor_state_splits_tabs_global_marks_registers_quickfix_scrollbind_and_diff() {
    let dir = tempdir().unwrap();
    let file_a = dir.path().join("a.txt");
    let file_b = dir.path().join("b.txt");
    let body_a: String = (0..40).map(|i| format!("line {i:02} alpha\n")).collect();
    let mut body_b = body_a.clone();
    body_b = body_b.replace("line 05 alpha", "line 05 café");
    fs::write(&file_a, &body_a).unwrap();
    fs::write(&file_b, &body_b).unwrap();

    let mut editor = EditorState::new();
    let bid_a = editor.open_file(&file_a).unwrap();
    let w1 = editor.active_window_id();
    editor.pin(bid_a);
    // Global mark 'A on file_a row 10
    let c10 = CharIdx(editor.active_buffer().rope().line_to_char(10) + 2);
    editor.set_cursor(c10);
    assert!(editor.set_mark('A'));

    // Open file_b in its own tab -> alternate buffer is file_a, "# resolves to file_a
    let bid_b = editor.open_file(&file_b).unwrap();
    assert_ne!(bid_a, bid_b);
    let ctx = editor.register_read_context(Some("pat"), Some("w"), Some("ins"));
    assert_eq!(ctx.current_file, file_b.to_str());
    assert_eq!(ctx.alternate_file, file_a.to_str());
    assert_eq!(
        editor
            .read_register_with(
                RegisterName::CurrentFile,
                Some("pat"),
                Some("w"),
                Some("ins")
            )
            .unwrap()
            .text,
        file_b.display().to_string()
    );
    assert_eq!(
        editor
            .read_register_with(
                RegisterName::AlternateFile,
                Some("pat"),
                Some("w"),
                Some("ins")
            )
            .unwrap()
            .text,
        file_a.display().to_string()
    );

    // Jump to global mark 'A switches back to file_a at row 10, col 2 and records jump
    let jumped = editor.jump_to_mark('A').unwrap().unwrap();
    assert_eq!(jumped, BufferPoint::new(BufferRow(10), 2));
    assert_eq!(editor.active_buffer_id(), bid_a);
    assert!(editor.jump_back().unwrap());
    assert_eq!(editor.active_buffer_id(), bid_b);
    assert!(editor.jump_forward().unwrap());
    assert_eq!(editor.active_buffer_id(), bid_a);

    // Split vertically, open file_b in w2, enable diff pair + scrollbind
    let w2 = editor.split_active(SplitAxis::Vertical, true);
    editor.switch_buffer(bid_b);
    editor.enable_diff_pair(w1, w2);
    editor.sync_visible_viewports(80, 24, |_, _| 5);

    let snap = editor.render_snapshot("NORMAL", None, None);
    let counts = (snap.windows.len(), snap.dividers.len(), snap.tabs.len());
    assert_eq!(counts, (2, 1, 2));
    let left_snap = snap.windows.iter().find(|w| w.window_id == w1).unwrap();
    let right_snap = snap.windows.iter().find(|w| w.window_id == w2).unwrap();
    assert_eq!(
        left_snap.diff_highlights.get(&BufferRow(5)),
        Some(&DiffRowKind::Modified)
    );
    assert_eq!(
        right_snap.diff_highlights.get(&BufferRow(5)),
        Some(&DiffRowKind::Modified)
    );
    assert!(right_snap.diff_inline.contains_key(&BufferRow(5)));

    // Jump to next diff hunk (`]c`) scrolls active window and scrollbinds sibling
    assert!(editor.jump_diff_hunk(true, 1));
    assert_eq!(editor.cursor_row_byte_col().0, BufferRow(5));

    // Edit file_b line 5 -> diff cache invalidates on BufferVersion bump
    let line5_start = editor.active_buffer().rope().line_to_byte(5);
    let line5_end = editor.active_buffer().rope().line_to_byte(6);
    let cs = ChangeSet::single(
        Edit::new(ByteIdx(line5_start), ByteIdx(line5_end), "line 05 alpha\n"),
        editor.active_buffer().rope(),
    )
    .unwrap();
    let tx = Transaction::new(cs, None, None, None, TxOrigin::User);
    editor.commit_active(tx).unwrap();
    let snap_after_fix = editor.render_snapshot("NORMAL", None, None);
    let right_after = snap_after_fix
        .windows
        .iter()
        .find(|w| w.window_id == w2)
        .unwrap();
    assert!(right_after.diff_highlights.is_empty());
    assert!(right_after.diff_inline.is_empty());

    // Undo restores the diff highlight
    editor.undo_active().unwrap().unwrap();
    let snap_after_undo = editor.render_snapshot("NORMAL", None, None);
    let right_undone = snap_after_undo
        .windows
        .iter()
        .find(|w| w.window_id == w2)
        .unwrap();
    assert_eq!(
        right_undone.diff_highlights.get(&BufferRow(5)),
        Some(&DiffRowKind::Modified)
    );

    // Quickfix window open & close preserves origin focus
    editor.quickfix_mut().set_entries(vec![QuickfixEntry {
        path: file_a.clone(),
        buffer_id: Some(bid_a),
        row: BufferRow(3),
        col: 1,
        text: "sample match".to_owned(),
        severity: DiagSeverity::Warning,
    }]);
    let qf_win = editor.open_quickfix_window(QfWindowKind::Quickfix);
    assert_eq!(editor.active_window_id(), qf_win);
    assert_eq!(editor.active_buffer().filetype(), Some("qf"));
    assert!(editor.active_buffer().readonly());
    assert!(editor.close_quickfix_window(QfWindowKind::Quickfix));
    assert_eq!(editor.active_window_id(), w2);

    // Tabs & E444 close behavior
    let t1 = editor.active_tab_id();
    editor.close_tab_by_id(editor.tab_order()[1]).unwrap();
    let t2 = editor.new_tab();
    assert_eq!(editor.tab_count(), 2);
    assert_eq!(editor.next_tab(), t1);
    assert_eq!(editor.prev_tab(), t2);
    editor.set_visual_selection(Some(VisualSelectionSnapshot {
        kind: VisualSelectionKind::Char,
        anchor: CharIdx(0),
        cursor: CharIdx(0),
        block_want_eol: false,
    }));
    let snap_tabs = editor.render_snapshot("VISUAL", None, None);
    assert_eq!(snap_tabs.tabs.len(), 2);
    assert!(snap_tabs.visual_selection.is_some());

    // Closing only window of t2 closes t2 and switches back to t1
    let _ = editor.close_active_window().unwrap();
    assert_eq!(editor.tab_count(), 1);
    assert_eq!(editor.active_tab_id(), t1);

    // Collapse splits on t1, then closing last window returns E444
    editor.only_active_window().unwrap();
    assert_eq!(
        editor.close_active_window(),
        Err(LayoutError::CannotCloseLastWindow)
    );

    // Default WindowOptions unchanged for M1 compatibility
    let opts = WindowOptions::default();
    assert!(opts.number);
    assert_eq!(opts.scrolloff, 10);
}

#[test]
fn scrollbind_non_diff_and_diff_filler_and_three_diff_windows_rule() {
    let mut editor = EditorState::new();
    let text_left: String = (0..60).map(|i| format!("left {i:02}\n")).collect();
    let mut text_right = String::new();
    for i in 0..60 {
        if i == 5 {
            text_right.push_str("inserted a\ninserted b\n");
        }
        writeln!(text_right, "left {i:02}").unwrap();
    }

    editor.open_text(&text_left, None);
    let w1 = editor.active_window_id();
    let w2 = editor.split_active(SplitAxis::Vertical, true);
    editor.open_text(&text_right, None);
    editor.sync_visible_viewports(80, 24, |_, _| 5);

    // 1. Non-diff scrollbind propagates delta
    editor.set_window_scrollbind(w1, true);
    editor.set_window_scrollbind(w2, true);
    editor.scroll_active_vertical(7);
    assert_eq!(editor.window(w2).unwrap().top_visual_row, VisualRow(7));
    assert_eq!(editor.window(w1).unwrap().top_visual_row, VisualRow(7));

    // 2. Single diff window emits NO diff highlights
    editor.set_active_diff(true);
    let snap1 = editor.render_snapshot("NORMAL", None, None);
    assert!(
        snap1
            .windows
            .iter()
            .all(|w| w.diff_highlights.is_empty() && w.diff_filler_before.is_empty())
    );

    // 3. Two diff windows emit filler_before on left pane for the 2 added lines on right
    editor.enable_diff_pair(w1, w2);
    let snap2 = editor.render_snapshot("NORMAL", None, None);
    let left_snap = snap2.windows.iter().find(|w| w.window_id == w1).unwrap();
    let right_snap = snap2.windows.iter().find(|w| w.window_id == w2).unwrap();
    assert_eq!(left_snap.diff_filler_before.get(&BufferRow(5)), Some(&2));
    assert_eq!(
        right_snap.diff_highlights.get(&BufferRow(5)),
        Some(&DiffRowKind::Added)
    );
    assert_eq!(
        right_snap.diff_highlights.get(&BufferRow(6)),
        Some(&DiffRowKind::Added)
    );

    // 4. Three diff windows -> active pairs with first other diff window in DFS order;
    //    3rd diff window receives empty diff highlights
    let w3 = editor.split_active(SplitAxis::Vertical, true);
    editor.set_active_diff(true);
    editor.sync_visible_viewports(120, 24, |_, _| 5);
    let snap3 = editor.render_snapshot("NORMAL", None, None);
    let w2_snap = snap3.windows.iter().find(|w| w.window_id == w2).unwrap();
    assert!(w2_snap.diff_highlights.is_empty());
    let w1_snap = snap3.windows.iter().find(|w| w.window_id == w1).unwrap();
    let w3_snap = snap3.windows.iter().find(|w| w.window_id == w3).unwrap();
    assert!(
        !w1_snap.diff_highlights.is_empty()
            || w1_snap.diff_filler_before.contains_key(&BufferRow(5))
    );
    assert!(!w3_snap.diff_highlights.is_empty());
}
