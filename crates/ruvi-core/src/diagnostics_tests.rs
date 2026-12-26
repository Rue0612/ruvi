use crate::coords::ByteIdx;
use crate::tx::{ChangeSet, Edit, Transaction, TxOrigin};

use super::*;

fn diag(range: Range<usize>, severity: DiagnosticSeverity, msg: &str) -> Diagnostic {
    Diagnostic {
        range,
        severity,
        message: msg.to_owned(),
        source: None,
        code: None,
        server: "ls".to_owned(),
    }
}

fn edit(buf: &mut Buffer, start: usize, end: usize, text: &str) {
    let changes =
        ChangeSet::single(Edit::new(ByteIdx(start), ByteIdx(end), text), buf.rope()).unwrap();
    buf.commit(Transaction::new(changes, None, None, None, TxOrigin::User))
        .unwrap();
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
fn severity_prefix_matches_all_four_levels() {
    assert_eq!(DiagnosticSeverity::Error.prefix(), "E:");
    assert_eq!(DiagnosticSeverity::Warn.prefix(), "W:");
    assert_eq!(DiagnosticSeverity::Info.prefix(), "I:");
    assert_eq!(DiagnosticSeverity::Hint.prefix(), "H:");
}

#[test]
fn float_lines_prefixes_single_and_multi_line_entries_with_aligned_indent() {
    let single = vec![diag(
        0..3,
        DiagnosticSeverity::Error,
        "mismatched types\nexpected u32, found &str",
    )];
    assert_eq!(
        float_lines(&single),
        vec![
            (DiagnosticSeverity::Error, "E: mismatched types".to_owned()),
            (
                DiagnosticSeverity::Error,
                "   expected u32, found &str".to_owned(),
            ),
        ]
    );

    let mut d1 = diag(0..3, DiagnosticSeverity::Error, "bad value\nsee docs");
    d1.source = Some("rustc".to_owned());
    d1.code = Some("E0308".to_owned());
    let mut d2 = diag(0..3, DiagnosticSeverity::Warn, "unused variable");
    d2.source = Some("clippy".to_owned());
    let d3 = diag(0..3, DiagnosticSeverity::Info, "note here");
    let d4 = diag(0..3, DiagnosticSeverity::Hint, "consider removing");

    assert_eq!(
        float_lines(&[d1, d2, d3, d4]),
        vec![
            (
                DiagnosticSeverity::Error,
                "1. E: rustc: bad value".to_owned(),
            ),
            (
                DiagnosticSeverity::Error,
                "      see docs [E0308]".to_owned(),
            ),
            (
                DiagnosticSeverity::Warn,
                "2. W: clippy: unused variable".to_owned(),
            ),
            (DiagnosticSeverity::Info, "3. I: note here".to_owned()),
            (
                DiagnosticSeverity::Hint,
                "4. H: consider removing".to_owned(),
            ),
        ]
    );
}
