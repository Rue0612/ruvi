#![forbid(unsafe_code)]
//! Gate 2 empirical challenger boundary and regression tests for `ruvi-core`.

use std::fs;

use ropey::Rope;
use ruvi_core::buffer::{Buffer, LineEnding};
use ruvi_core::coords::{
    BufferPoint, BufferRow, ByteIdx, CharIdx, DisplayCol, VisualPoint, VisualRow,
};
use ruvi_core::display_map::DisplayMap;
use ruvi_core::extmarks::Gravity;
use ruvi_core::extmarks::NamespaceId;
use ruvi_core::io::{
    MAX_NORMAL_FILE_BYTES, MAX_NORMAL_LINE_BYTES, load_bytes, load_file, save_file,
};
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};
use tempfile::tempdir;

#[test]
fn extmarks_multi_edit_gravity_and_undo_redo_boundary() {
    let mut buf = Buffer::from_text("hello world!");
    let ns = NamespaceId(7);

    // Mark [0, 5) ("hello") with Left/Right, and [6, 11) ("world") with Right/Left,
    // plus a zero-width point mark at byte 5 with Right gravity.
    let m_hello = buf.extmarks_mut().add(
        ns,
        ByteIdx(0),
        Some(ByteIdx(5)),
        Gravity::Left,
        Gravity::Right,
        None,
        None,
    );
    let m_world = buf.extmarks_mut().add(
        ns,
        ByteIdx(6),
        Some(ByteIdx(11)),
        Gravity::Right,
        Gravity::Left,
        None,
        None,
    );
    let m_point = buf.extmarks_mut().add(
        ns,
        ByteIdx(5),
        None,
        Gravity::Right,
        Gravity::Right,
        None,
        None,
    );

    // Multi-edit ChangeSet:
    // 1. Insert ">>" at byte 0
    // 2. Replace " " (5..6) with ":::"
    // 3. Delete "!" (11..12)
    let cs = ChangeSet::from_edits(
        vec![
            Edit::new(ByteIdx(0), ByteIdx(0), ">>"),
            Edit::new(ByteIdx(5), ByteIdx(6), ":::"),
            Edit::new(ByteIdx(11), ByteIdx(12), ""),
        ],
        buf.rope(),
    )
    .unwrap();
    let tx = Transaction::new(
        cs,
        Some(CharIdx(0)),
        Some(CharIdx(14)),
        None,
        TxOrigin::User,
    );
    buf.commit(tx).unwrap();

    assert_eq!(buf.rope().to_string(), ">>hello:::world");
    // m_hello: start=0 (Left at 0..0 -> 0), end=5 (5==s of 5..6 -> 2+5=7)
    assert_eq!(buf.extmarks().get(m_hello).unwrap().start, ByteIdx(0));
    assert_eq!(buf.extmarks().get(m_hello).unwrap().end, Some(ByteIdx(7)));
    // m_world: start=6 (6==e of 5..6 -> 2 + 5 + 3 = 10), end=11 (11==s of 11..12 -> 15)
    assert_eq!(buf.extmarks().get(m_world).unwrap().start, ByteIdx(10));
    assert_eq!(buf.extmarks().get(m_world).unwrap().end, Some(ByteIdx(15)));
    // m_point: 5==s of 5..6 -> 2+5=7
    assert_eq!(buf.extmarks().get(m_point).unwrap().start, ByteIdx(7));

    // Undo restores exact pre-edit positions
    buf.undo().unwrap().unwrap();
    assert_eq!(buf.rope().to_string(), "hello world!");
    assert_eq!(buf.extmarks().get(m_hello).unwrap().start, ByteIdx(0));
    assert_eq!(buf.extmarks().get(m_hello).unwrap().end, Some(ByteIdx(5)));
    assert_eq!(buf.extmarks().get(m_world).unwrap().start, ByteIdx(6));
    assert_eq!(buf.extmarks().get(m_world).unwrap().end, Some(ByteIdx(11)));
    assert_eq!(buf.extmarks().get(m_point).unwrap().start, ByteIdx(5));

    // Redo restores shifted positions
    buf.redo().unwrap().unwrap();
    assert_eq!(buf.rope().to_string(), ">>hello:::world");
    assert_eq!(buf.extmarks().get(m_hello).unwrap().start, ByteIdx(0));
    assert_eq!(buf.extmarks().get(m_hello).unwrap().end, Some(ByteIdx(7)));
    assert_eq!(buf.extmarks().get(m_world).unwrap().start, ByteIdx(10));
    assert_eq!(buf.extmarks().get(m_world).unwrap().end, Some(ByteIdx(15)));
    assert_eq!(buf.extmarks().get(m_point).unwrap().start, ByteIdx(7));
}

#[test]
fn display_map_width_0_1_2_wide_tabs_breakindent_roundtrips() {
    let rope = Rope::from_str("\t🦀界a\n  \tbc");
    let mut dm = DisplayMap::new();

    for width in [0u16, 1, 2, 3, 4] {
        for breakindent in [false, true] {
            dm.rebuild(&rope, width, true, breakindent, 4);
            assert!(dm.visual_line_count() >= rope.len_lines());

            for vidx in 0..dm.visual_line_count() {
                for vcol in 0..12 {
                    let bp = dm.visual_to_buffer(VisualRow(vidx), DisplayCol(vcol), &rope);
                    let vp = dm.buffer_to_visual(bp.row, bp.byte_col, &rope);
                    assert_eq!(
                        vp.row,
                        VisualRow(vidx),
                        "width={width} breakindent={breakindent} vidx={vidx} vcol={vcol} bp={bp:?} vp={vp:?}"
                    );
                }
            }
        }
    }

    // Exact check at width=2 with breakindent=true: max_indent = 0
    dm.rebuild(&rope, 2, true, true, 4);
    assert_eq!(
        dm.buffer_to_visual(BufferRow(0), 1, &rope),
        VisualPoint::new(VisualRow(1), DisplayCol(0))
    );
    assert_eq!(
        dm.visual_to_buffer(VisualRow(1), DisplayCol(1), &rope),
        BufferPoint::new(BufferRow(0), 1)
    );
}

#[cfg(unix)]
#[test]
fn io_broken_symlink_readonly_perms_bom_crlf_and_thresholds() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let dir = tempdir().unwrap();

    // 1. Broken symlink loads as [New] and saving creates the target without replacing symlink
    let target = dir.path().join("deferred_target.txt");
    let broken = dir.path().join("broken_link.txt");
    symlink(&target, &broken).unwrap();

    let mut broken_buf = load_file(&broken).unwrap();
    assert_eq!(broken_buf.len_bytes(), 0);
    assert!(!broken_buf.readonly());
    let tx = Transaction::new(
        ChangeSet::single(
            Edit::new(ByteIdx(0), ByteIdx(0), "created"),
            broken_buf.rope(),
        )
        .unwrap(),
        None,
        None,
        None,
        TxOrigin::User,
    );
    broken_buf.commit(tx).unwrap();
    save_file(&mut broken_buf, None, false).unwrap();
    assert!(
        fs::symlink_metadata(&broken)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read_to_string(&target).unwrap(), "created");

    // 2. Existing 0o444 file permissions + BOM + CRLF + no trailing newline preserved on save
    let ro_path = dir.path().join("ro_bom_crlf.txt");
    let raw = b"\xEF\xBB\xBFfirst\r\nsecond";
    fs::write(&ro_path, raw).unwrap();
    fs::set_permissions(&ro_path, fs::Permissions::from_mode(0o444)).unwrap();

    let mut ro_buf = load_file(&ro_path).unwrap();
    assert!(ro_buf.has_bom());
    assert_eq!(ro_buf.line_ending(), LineEnding::CrLf);
    save_file(&mut ro_buf, None, false).unwrap();
    assert_eq!(fs::read(&ro_path).unwrap(), raw);
    assert_eq!(
        fs::metadata(&ro_path).unwrap().permissions().mode() & 0o777,
        0o444
    );

    // 3. Exact 10 KiB line threshold boundary
    let exact_10k = "a".repeat(MAX_NORMAL_LINE_BYTES);
    let ok_buf = load_bytes(exact_10k.as_bytes());
    assert!(!ok_buf.large_file_guard());
    assert!(!ok_buf.readonly());

    let over_10k = "a".repeat(MAX_NORMAL_LINE_BYTES + 1);
    let guarded_buf = load_bytes(over_10k.as_bytes());
    assert!(guarded_buf.large_file_guard());
    assert!(guarded_buf.readonly());
}

/// Regression test for `ruvi_core::io::trim_incomplete_trailing_utf8`:
/// When a valid UTF-8 file larger than `MAX_NORMAL_FILE_BYTES` (10 MiB) has a
/// multi-byte character (`🦀`, 4 bytes) ending 1 byte before the 10 MiB cap
/// and another multi-byte character (`é`, 2 bytes) straddling the 10 MiB cap,
/// `&bytes[len - 4..]` starts mid-codepoint (`0x9F`) so `from_utf8` fails with
/// `error_len() == Some(1)` instead of `None`, leaving the trailing incomplete
/// `0xC3` byte untrimmed and falsely marking valid UTF-8 as `encoding_lossy`.
#[test]
fn io_valid_utf8_over_10mib_with_multibyte_chars_near_boundary_is_not_lossy() {
    let limit = usize::try_from(MAX_NORMAL_FILE_BYTES).unwrap();
    let mut valid_utf8 = vec![b'a'; limit - 5];
    // 4-byte emoji at [limit - 5 .. limit - 1]
    valid_utf8.extend_from_slice("🦀".as_bytes());
    // 2-byte 'é' straddling [limit - 1 .. limit + 1]
    valid_utf8.extend_from_slice("é".as_bytes());
    valid_utf8.extend_from_slice(b"tail\n");

    assert!(std::str::from_utf8(&valid_utf8).is_ok());

    let buf = load_bytes(&valid_utf8);
    assert!(buf.large_file_guard());
    assert!(buf.readonly());
    assert!(
        !buf.encoding_lossy(),
        "valid UTF-8 truncated at 10 MiB must not be flagged encoding_lossy"
    );
    assert!(
        !buf.rope().to_string().ends_with('\u{FFFD}'),
        "truncated prefix must not contain replacement char U+FFFD"
    );
}
