use std::fmt::Write as _;

use crate::coords::{BufferRow, ByteIdx};
use crate::editor::EditorState;
use crate::layout::SplitAxis;
use crate::tx::{ChangeSet, Edit, Transaction, TxOrigin};

use super::*;

fn diag(range: Range<usize>, severity: DiagnosticSeverity, msg: &str) -> Diagnostic {
    diag_from("ls", range, severity, msg)
}

fn diag_from(
    server: &str,
    range: Range<usize>,
    severity: DiagnosticSeverity,
    msg: &str,
) -> Diagnostic {
    Diagnostic {
        range,
        severity,
        message: msg.to_owned(),
        source: None,
        code: None,
        server: server.to_owned(),
    }
}

fn edit(buf: &mut Buffer, start: usize, end: usize, text: &str) {
    let changes =
        ChangeSet::single(Edit::new(ByteIdx(start), ByteIdx(end), text), buf.rope()).unwrap();
    buf.commit(Transaction::new(changes, None, None, None, TxOrigin::User))
        .unwrap();
}

fn assert_matches_for_buffer(
    store: &DiagnosticStore,
    id: BufferId,
    buf: &Buffer,
    viewports: &[Range<usize>],
) {
    let all = store.for_buffer(id, buf);
    assert_eq!(store.counts_for_buffer(id, buf), counts(&all));
    for vp in viewports {
        assert_eq!(
            store.rows_for_buffer(id, buf, vp.clone()),
            rows(&all, buf, vp.clone()),
            "mismatch for viewport {vp:?}"
        );
    }
}

const ID: BufferId = BufferId(1);

#[test]
fn diagnostics_follow_the_text_they_were_published_for() {
    let mut buf = Buffer::from_text("let x = 1;\nlet y = 2;\n");
    let v0 = buf.version();
    let mut store = DiagnosticStore::default();
    // The server looked at v0 and flagged `y` (byte 15).
    edit(&mut buf, 0, 0, "// head\n");
    assert!(store.publish(
        ID,
        "ls",
        v0,
        vec![diag(15..16, DiagnosticSeverity::Error, "bad y")],
        &buf
    ));
    let at = |buf: &Buffer, store: &DiagnosticStore| {
        let d = store.for_buffer(ID, buf);
        buf.rope().byte_slice(d[0].range.clone()).to_string()
    };
    assert_eq!(at(&buf, &store), "y");
    // More edits: typing before, undo, redo.
    edit(&mut buf, 0, 0, "// more\n");
    edit(&mut buf, 25, 26, "");
    assert_eq!(at(&buf, &store), "y");
    buf.undo().unwrap();
    buf.undo().unwrap();
    assert_eq!(at(&buf, &store), "y");
    store.rebase_buffer(ID, &buf);
    buf.redo().unwrap();
    assert_eq!(at(&buf, &store), "y");
}

#[test]
fn deleting_the_range_removes_the_diagnostic_and_typing_at_its_end_stays_out() {
    let mut buf = Buffer::from_text("foo bar");
    let mut store = DiagnosticStore::default();
    let v = buf.version();
    store.publish(
        ID,
        "ls",
        v,
        vec![diag(0..3, DiagnosticSeverity::Warn, "w")],
        &buf,
    );
    edit(&mut buf, 3, 3, "!");
    assert_eq!(store.for_buffer(ID, &buf)[0].range, 0..3);
    edit(&mut buf, 0, 0, ">");
    assert_eq!(store.for_buffer(ID, &buf)[0].range, 1..4);
    edit(&mut buf, 0, 5, "");
    assert_eq!(store.for_buffer(ID, &buf), [] as [_; 0]);
    assert_eq!(store.counts_for_buffer(ID, &buf), [0; 4]);
    assert!(store.rows_for_buffer(ID, &buf, 0..5).is_empty());
}

#[test]
fn a_publish_for_an_unreachable_version_is_dropped() {
    let mut buf = Buffer::from_text("a");
    let mut store = DiagnosticStore::default();
    let old = buf.version();
    for _ in 0..200 {
        let end = buf.len_bytes();
        edit(&mut buf, end, end, "a");
    }
    assert!(!store.publish(
        ID,
        "ls",
        old,
        vec![diag(0..1, DiagnosticSeverity::Error, "e")],
        &buf
    ));
    assert!(store.is_empty());
}

#[test]
fn an_empty_publish_clears_only_that_server() {
    let buf = Buffer::from_text("abc");
    let mut store = DiagnosticStore::default();
    let v = buf.version();
    store.publish(
        ID,
        "a",
        v,
        vec![diag(0..1, DiagnosticSeverity::Hint, "x")],
        &buf,
    );
    store.publish(
        ID,
        "b",
        v,
        vec![diag(1..2, DiagnosticSeverity::Hint, "y")],
        &buf,
    );
    store.publish(ID, "a", v, vec![], &buf);
    let left = store.for_buffer(ID, &buf);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].message, "y");
    assert_eq!(store.counts_for_buffer(ID, &buf), [0, 0, 0, 1]);
}

#[test]
fn rows_give_signs_underlines_and_virtual_text() {
    let buf = Buffer::from_text("one\ntwo three\nfour\n");
    let d = vec![
        diag(4..7, DiagnosticSeverity::Warn, "careful\nmore"),
        diag(4..7, DiagnosticSeverity::Error, "broken"),
        diag(8..13, DiagnosticSeverity::Hint, "hint"),
        diag(1..6, DiagnosticSeverity::Error, "spans"),
    ];
    let rows = rows(&d, &buf, 0..4);
    let r1 = &rows[&1];
    assert_eq!(r1.sign, Some(DiagnosticSeverity::Error));
    assert_eq!(
        r1.virtual_text,
        vec![
            (DiagnosticSeverity::Error, "broken".to_owned()),
            (DiagnosticSeverity::Warn, "careful".to_owned()),
            (DiagnosticSeverity::Hint, "hint".to_owned()),
        ]
    );
    assert!(r1.underlines.contains(&(0, 3, DiagnosticSeverity::Warn)));
    assert_eq!(r1.underlines.last().unwrap().2, DiagnosticSeverity::Error);
    // The hint is not underlined; the multi-line error covers rows 0-1.
    assert!(rows[&0].underlines.iter().any(|&(f, _, _)| f == 1));
    assert!(
        rows[&1]
            .underlines
            .iter()
            .any(|&(f, t, s)| f == 0 && t == 2 && s == DiagnosticSeverity::Error)
    );
    // Only visible rows.
    assert!(!super::rows(&d, &buf, 2..3).contains_key(&1));
}

#[test]
fn jumps_wrap_and_repeat() {
    let d = vec![
        diag(2..3, DiagnosticSeverity::Error, "a"),
        diag(10..11, DiagnosticSeverity::Warn, "b"),
    ];
    assert_eq!(jump_target(&d, 0, true, 1).unwrap().range.start, 2);
    assert_eq!(jump_target(&d, 2, true, 1).unwrap().range.start, 10);
    assert_eq!(
        jump_target(&d, 10, true, 1).unwrap().range.start,
        2,
        "wraps"
    );
    assert_eq!(
        jump_target(&d, 2, false, 1).unwrap().range.start,
        10,
        "wraps"
    );
    assert_eq!(jump_target(&d, 0, true, 2).unwrap().range.start, 10);
    assert!(jump_target(&[], 0, true, 1).is_none());
}

#[test]
fn multiline_diagnostics_spanning_into_viewport_match_for_buffer() {
    let mut text = String::new();
    for i in 0..20 {
        let _ = writeln!(text, "line_{i:02}_content");
    }
    let buf = Buffer::from_text(&text);
    let rope = buf.rope();
    let v = buf.version();
    let mut store = DiagnosticStore::default();
    store.publish(
        ID,
        "ls",
        v,
        vec![
            // Starts far above viewport, ends inside viewport row 10.
            diag(
                rope.line_to_byte(1) + 2..rope.line_to_byte(10) + 5,
                DiagnosticSeverity::Error,
                "long error",
            ),
            // Starts above viewport, spans all the way past viewport.
            diag(
                rope.line_to_byte(3)..rope.line_to_byte(18) + 3,
                DiagnosticSeverity::Warn,
                "long warn",
            ),
            // Non-underlined multiline info spanning into viewport (must not add sign/underline).
            diag(
                rope.line_to_byte(2)..rope.line_to_byte(12),
                DiagnosticSeverity::Info,
                "long info",
            ),
            // Short diagnostic entirely before viewport.
            diag(
                rope.line_to_byte(4)..rope.line_to_byte(4) + 4,
                DiagnosticSeverity::Error,
                "above",
            ),
            // Short diagnostic inside viewport.
            diag(
                rope.line_to_byte(11) + 1..rope.line_to_byte(11) + 6,
                DiagnosticSeverity::Hint,
                "inside",
            ),
            // Short diagnostic after viewport.
            diag(
                rope.line_to_byte(16)..rope.line_to_byte(16) + 4,
                DiagnosticSeverity::Error,
                "below",
            ),
        ],
        &buf,
    );

    let viewports = [0..0, 0..5, 8..13, 10..11, 15..25, 25..30];
    assert_matches_for_buffer(&store, ID, &buf, &viewports);

    // Confirm the long error renders an underline on row 10 even though it starts on row 1.
    let mid = store.rows_for_buffer(ID, &buf, 8..13);
    assert!(
        mid[&10]
            .underlines
            .iter()
            .any(|&(f, t, s)| f == 0 && t == 5 && s == DiagnosticSeverity::Error)
    );
    assert_eq!(mid[&10].sign, None);
}

#[test]
fn empty_ranges_at_line_boundaries_and_eof_match_for_buffer() {
    for text in ["alpha\nbeta\ngamma\n", "alpha\nbeta\ngamma", ""] {
        let buf = Buffer::from_text(text);
        let rope = buf.rope();
        let len = rope.len_bytes();
        let v = buf.version();
        let mut items = vec![
            diag(0..0, DiagnosticSeverity::Error, "bof"),
            diag(len..len, DiagnosticSeverity::Warn, "eof"),
        ];
        if rope.len_lines() >= 2 {
            let l1 = rope.line_to_byte(1);
            items.push(diag(l1..l1, DiagnosticSeverity::Error, "line1 start"));
            items.push(diag(
                l1.saturating_sub(1)..l1,
                DiagnosticSeverity::Warn,
                "ends at line1 start",
            ));
        }
        let mut store = DiagnosticStore::default();
        store.publish(ID, "ls", v, items, &buf);
        let viewports = [0..1, 1..2, 2..3, 0..5, 3..6];
        assert_matches_for_buffer(&store, ID, &buf, &viewports);
    }
}

#[test]
fn multi_server_tie_breaking_matches_for_buffer() {
    let buf = Buffer::from_text("first line here\nsecond line here\nthird line here\n");
    let rope = buf.rope();
    let v = buf.version();
    let l1 = rope.line_to_byte(1);
    let mut store = DiagnosticStore::default();

    // Publish in reverse server-name order with overlapping starts, equal severities,
    // and interleaved byte offsets across servers.
    store.publish(
        ID,
        "z-server",
        v,
        vec![
            diag_from(
                "z-server",
                l1 + 6..l1 + 10,
                DiagnosticSeverity::Error,
                "z-err-6",
            ),
            diag_from("z-server", l1..l1 + 4, DiagnosticSeverity::Warn, "z-warn-0"),
            diag_from(
                "z-server",
                l1 + 2..l1 + 5,
                DiagnosticSeverity::Error,
                "z-err-2",
            ),
        ],
        &buf,
    );
    store.publish(
        ID,
        "a-server",
        v,
        vec![
            diag_from(
                "a-server",
                l1 + 4..l1 + 8,
                DiagnosticSeverity::Error,
                "a-err-4",
            ),
            diag_from("a-server", l1..l1 + 4, DiagnosticSeverity::Warn, "a-warn-0"),
            diag_from(
                "a-server",
                l1 + 2..l1 + 5,
                DiagnosticSeverity::Error,
                "a-err-2",
            ),
        ],
        &buf,
    );

    let viewports = [0..1, 1..2, 0..4];
    assert_matches_for_buffer(&store, ID, &buf, &viewports);

    let row1 = &store.rows_for_buffer(ID, &buf, 1..2)[&1];
    let msgs: Vec<&str> = row1.virtual_text.iter().map(|(_, m)| m.as_str()).collect();
    assert_eq!(
        msgs,
        vec![
            "a-err-2", "z-err-2", "a-err-4", "z-err-6", "a-warn-0", "z-warn-0"
        ]
    );
}

#[test]
fn stale_unrebased_entries_match_for_buffer_and_update_after_rebase() {
    let mut buf = Buffer::from_text("aaa\nbbb\nccc\nddd\n");
    let v0 = buf.version();
    let mut store = DiagnosticStore::default();
    store.publish(
        ID,
        "a",
        v0,
        vec![
            diag_from("a", 4..7, DiagnosticSeverity::Error, "on bbb"),
            diag_from("a", 8..11, DiagnosticSeverity::Warn, "on ccc"),
        ],
        &buf,
    );
    store.publish(
        ID,
        "b",
        v0,
        vec![diag_from("b", 12..15, DiagnosticSeverity::Info, "on ddd")],
        &buf,
    );

    // Edit without calling `rebase_buffer`: entries are stale.
    edit(&mut buf, 0, 0, "new0\nnew1\n");
    assert_matches_for_buffer(&store, ID, &buf, &[0..3, 2..6, 0..10]);

    // Delete the range of "on bbb" while still stale.
    let bbb_start = buf.rope().line_to_byte(3);
    edit(&mut buf, bbb_start, bbb_start + 3, "");
    assert_matches_for_buffer(&store, ID, &buf, &[0..10, 3..6]);

    // Now rebase and verify cached counts and pre-sorted index match.
    store.rebase_buffer(ID, &buf);
    assert_matches_for_buffer(&store, ID, &buf, &[0..10, 3..6]);

    // Undo restores the diagnostic while stale again.
    buf.undo().unwrap();
    assert_matches_for_buffer(&store, ID, &buf, &[0..10, 2..6]);
}

#[test]
fn viewport_slice_skips_offscreen_diagnostics() {
    let mut text = String::new();
    for i in 0..500 {
        let _ = writeln!(text, "let var_{i:04} = {i};");
    }
    let buf = Buffer::from_text(&text);
    let rope = buf.rope();
    let v = buf.version();
    let items: Vec<Diagnostic> = (0..500)
        .map(|i| {
            let start = rope.line_to_byte(i);
            diag(start..start + 3, DiagnosticSeverity::Error, "e")
        })
        .collect();
    let mut store = DiagnosticStore::default();
    store.publish(ID, "ls", v, items, &buf);

    let entry = &store.sets[&(ID, "ls".to_owned())];
    let (_, view_start, next_line) = viewport_byte_bounds(rope, 250..270).unwrap();
    let slice = entry.viewport_slice(view_start, next_line);
    assert_eq!(slice.len(), 20);
    assert_eq!(entry.counts, [500, 0, 0, 0]);
}

#[test]
fn render_snapshot_with_5000_diagnostics_across_4_split_windows_matches_for_buffer() {
    use DiagnosticSeverity as Sev;
    const LINES: usize = 5_000;
    let mut text = String::with_capacity(LINES * 32);
    for i in 0..LINES {
        let _ = writeln!(text, "let item_{i:05} = compute({i});");
    }

    let mut editor = EditorState::new();
    let buf_id = editor.open_text(&text, None);
    editor.switch_buffer(buf_id);

    let sevs = [Sev::Error, Sev::Warn, Sev::Info, Sev::Hint];
    let (base, diags) = {
        let buf = editor.buffer(buf_id).unwrap();
        let rope = buf.rope();
        let items = (0..LINES)
            .map(|i| {
                let start = rope.line_to_byte(i);
                let end = if i % 100 == 0 && i + 3 < LINES {
                    rope.line_to_byte(i + 3) + 4
                } else {
                    start + 3
                };
                diag(start..end, sevs[i % 4], "diagnostic message")
            })
            .collect();
        (buf.version(), items)
    };
    assert!(editor.publish_diagnostics(buf_id, "rust-analyzer", base, diags));

    let w1 = editor.active_window_id();
    let w2 = editor.split_active(SplitAxis::Vertical, true);
    let w3 = editor.split_active(SplitAxis::Horizontal, true);
    editor.focus_window(w1);
    let w4 = editor.split_active(SplitAxis::Horizontal, true);

    let rope = editor.buffer(buf_id).unwrap().rope().clone();
    for (wid, row) in [(w1, 10), (w2, 1_200), (w3, 2_500), (w4, 4_200)] {
        editor.focus_window(wid);
        editor.set_cursor(crate::coords::CharIdx(rope.line_to_char(row)));
    }
    editor.sync_visible_viewports(160, 48, |_, _| 6);

    let snap = editor.render_snapshot("NORMAL", None, None);
    assert_eq!(snap.windows.len(), 4);

    let all = editor.active_diagnostics();
    let expected_counts = counts(&all);
    let buf = editor.buffer(buf_id).unwrap();
    for win_snap in &snap.windows {
        assert_eq!(win_snap.diagnostic_counts, expected_counts);
        let top = win_snap.top_visual_row.0;
        let vis_rows = top..(top + usize::from(win_snap.rect.height) + 2);
        let expected_rows: BTreeMap<BufferRow, DiagnosticRow> = rows(&all, buf, vis_rows)
            .into_iter()
            .map(|(r, d)| (BufferRow(r), d))
            .collect();
        assert_eq!(win_snap.diagnostics, expected_rows);
    }
}
