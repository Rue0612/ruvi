use super::*;
use crate::extmarks::{Gravity, NamespaceId};
use crate::tx::{ChangeSet, Edit};

/// Only LF, CRLF and a lone CR end a line, as in the LSP specification.
/// Unicode separators such as U+2028 stay inside the line, as in Neovim;
/// otherwise buffer rows would disagree with LSP positions.
#[test]
fn only_lf_cr_and_crlf_break_lines() {
    for sep in ['\u{000B}', '\u{000C}', '\u{0085}', '\u{2028}', '\u{2029}'] {
        let text = format!("a{sep}b\nc");
        let buf = Buffer::from_text(&text);
        assert_eq!(buf.len_lines(), 2, "{sep:?} must not break a line");
        assert_eq!(
            buf.line(BufferRow(0)).unwrap().to_string(),
            format!("a{sep}b\n")
        );
    }

    let buf = Buffer::from_text("a\r\nb\rc\nd");
    assert_eq!(buf.len_lines(), 4);
    assert_eq!(buf.line(BufferRow(0)).unwrap().to_string(), "a\r\n");
    assert_eq!(buf.line(BufferRow(1)).unwrap().to_string(), "b\r");
}

#[test]
fn insert_group_coalescing_version_extmarks_and_dirty_tracking() {
    let mut buf = Buffer::from_text("hello world");
    assert!(!buf.is_dirty());
    assert_eq!(buf.version(), BufferVersion(0));

    let mark_id = buf.extmarks_mut().add(
        NamespaceId(1),
        ByteIdx(6),
        Some(ByteIdx(11)),
        Gravity::Right,
        Gravity::Left,
        None,
        None,
    );

    let gid = buf.next_undo_group_id();

    // Commit 1 in InsertGroup: insert "!" at byte 5
    let tx1 = Transaction::new(
        ChangeSet::single(Edit::new(ByteIdx(5), ByteIdx(5), "!"), buf.rope()).unwrap(),
        Some(CharIdx(5)),
        Some(CharIdx(6)),
        Some(gid),
        TxOrigin::InsertGroup,
    );
    let edits1 = buf.commit(tx1).unwrap();
    assert_eq!(edits1.len(), 1);
    assert_eq!(buf.version(), BufferVersion(1));
    assert_eq!(buf.undo_depth(), 1);
    assert!(buf.is_dirty());

    // Commit 2 in same InsertGroup: insert "?" at byte 6
    let tx2 = Transaction::new(
        ChangeSet::single(Edit::new(ByteIdx(6), ByteIdx(6), "?"), buf.rope()).unwrap(),
        Some(CharIdx(6)),
        Some(CharIdx(7)),
        Some(gid),
        TxOrigin::InsertGroup,
    );
    let edits2 = buf.commit(tx2).unwrap();
    assert_eq!(edits2.len(), 1);
    // Each commit increments BufferVersion
    assert_eq!(buf.version(), BufferVersion(2));
    // Coalesced into 1 undo entry
    assert_eq!(buf.undo_depth(), 1);
    assert_eq!(buf.rope().to_string(), "hello!? world");

    // Extmark shifted by +2 bytes to [8, 13)
    assert_eq!(buf.extmarks().get(mark_id).unwrap().start, ByteIdx(8));
    assert_eq!(buf.extmarks().get(mark_id).unwrap().end, Some(ByteIdx(13)));

    // Single undo reverts both coalesced edits, restores cursor, extmarks, and clean state
    let undone = buf.undo().unwrap().unwrap();
    assert_eq!(undone.cursor, Some(CharIdx(5)));
    assert_eq!(buf.rope().to_string(), "hello world");
    assert_eq!(buf.version(), BufferVersion(3));
    assert!(!buf.is_dirty());
    assert_eq!(buf.extmarks().get(mark_id).unwrap().start, ByteIdx(6));
    assert_eq!(buf.extmarks().get(mark_id).unwrap().end, Some(ByteIdx(11)));

    // Single redo restores entire coalesced group, the cursor before it, extmarks, and dirty state
    let redone = buf.redo().unwrap().unwrap();
    assert_eq!(redone.cursor, Some(CharIdx(5)));
    assert_eq!(buf.rope().to_string(), "hello!? world");
    assert_eq!(buf.version(), BufferVersion(4));
    assert!(buf.is_dirty());
    assert_eq!(buf.extmarks().get(mark_id).unwrap().start, ByteIdx(8));
    assert_eq!(buf.extmarks().get(mark_id).unwrap().end, Some(ByteIdx(13)));
}

#[test]
fn noop_commit_does_not_bump_version_or_dirty() {
    let mut buf = Buffer::from_text("abc");
    let tx = Transaction::new(ChangeSet::empty(), None, None, None, TxOrigin::User);
    let edits = buf.commit(tx).unwrap();
    assert_eq!(edits, [] as [_; 0]);
    assert_eq!(buf.version(), BufferVersion(0));
    assert!(!buf.is_dirty());
    assert_eq!(buf.undo_depth(), 0);
}

#[test]
fn dirty_state_tracks_save_point_across_undo_redo_and_branch_truncation() {
    let mut buf = Buffer::from_text("abc");
    let tx1 = Transaction::new(
        ChangeSet::single(Edit::new(ByteIdx(3), ByteIdx(3), "d"), buf.rope()).unwrap(),
        None,
        None,
        None,
        TxOrigin::User,
    );
    buf.commit(tx1).unwrap();
    buf.mark_saved();
    assert!(!buf.is_dirty());

    // Undo back before save point -> dirty
    buf.undo().unwrap().unwrap();
    assert!(buf.is_dirty());

    // Redo back to save point -> clean again
    buf.redo().unwrap().unwrap();
    assert!(!buf.is_dirty());

    // Undo past save point and commit a new branch -> save point unreachable -> stays dirty
    buf.undo().unwrap().unwrap();
    assert!(buf.is_dirty());
    let tx2 = Transaction::new(
        ChangeSet::single(Edit::new(ByteIdx(3), ByteIdx(3), "e"), buf.rope()).unwrap(),
        None,
        None,
        None,
        TxOrigin::User,
    );
    buf.commit(tx2).unwrap();
    assert!(buf.is_dirty());
    assert!(!buf.can_redo());
    buf.undo().unwrap().unwrap();
    assert!(buf.is_dirty());
}

/// Commits a single user edit replacing `start..end` with `text`.
fn edit(buf: &mut Buffer, start: usize, end: usize, text: &str) {
    let changes =
        ChangeSet::single(Edit::new(ByteIdx(start), ByteIdx(end), text), buf.rope()).unwrap();
    buf.commit(Transaction::new(changes, None, None, None, TxOrigin::User))
        .unwrap();
}

/// Rebuilds the current text from the text of `version` and the recorded changes.
fn replay_since(buf: &Buffer, version: BufferVersion, mut text: Rope) -> Option<String> {
    for change in buf.changes_since(version)? {
        assert_eq!(
            text, change.pre_image,
            "pre_image must be the text before the change"
        );
        apply_changeset_unchecked(&mut text, &change.changes);
    }
    Some(text.to_string())
}

#[test]
fn changes_since_replays_commits_undo_and_redo() {
    let mut buf = Buffer::from_text("hello world");
    let v0 = buf.version();
    edit(&mut buf, 0, 5, "goodbye");
    let v1 = buf.version();
    let text_v1 = buf.rope().clone();
    edit(&mut buf, 13, 13, "!");
    buf.undo().unwrap();
    buf.redo().unwrap();

    assert_eq!(buf.rope().to_string(), "goodbye world!");
    assert_eq!(buf.changes_since(v0).unwrap().count(), 4);
    assert_eq!(
        replay_since(&buf, v0, Rope::from_str("hello world")).as_deref(),
        Some("goodbye world!")
    );
    assert_eq!(
        replay_since(&buf, v1, text_v1).as_deref(),
        Some("goodbye world!")
    );
    assert_eq!(buf.changes_since(buf.version()).unwrap().count(), 0);
    assert!(buf.changes_since(buf.version().next()).is_none());
}

#[test]
fn changes_since_records_each_step_of_a_coalesced_undo() {
    let mut buf = Buffer::from_text("ab");
    let gid = buf.next_undo_group_id();
    for (at, ch) in [(1, "x"), (2, "y")] {
        let changes =
            ChangeSet::single(Edit::new(ByteIdx(at), ByteIdx(at), ch), buf.rope()).unwrap();
        buf.commit(Transaction::new(
            changes,
            None,
            None,
            Some(gid),
            TxOrigin::InsertGroup,
        ))
        .unwrap();
    }
    let before_undo = buf.version();
    let text = buf.rope().clone();
    buf.undo().unwrap();

    let steps: Vec<_> = buf.changes_since(before_undo).unwrap().collect();
    assert_eq!(steps.len(), 2);
    assert!(steps.iter().all(|step| step.version == buf.version()));
    assert_eq!(replay_since(&buf, before_undo, text).as_deref(), Some("ab"));
}

#[test]
fn changes_since_forgets_history_past_the_cap() {
    let mut buf = Buffer::new();
    for _ in 0..=CHANGE_HISTORY_CAP {
        let end = buf.len_bytes();
        edit(&mut buf, end, end, "a");
    }
    assert!(buf.changes_since(BufferVersion(0)).is_none());
    assert_eq!(
        buf.changes_since(BufferVersion(1)).unwrap().count(),
        CHANGE_HISTORY_CAP
    );
}

#[test]
fn changes_since_drops_a_whole_version_when_evicting() {
    let mut buf = Buffer::from_text("");
    let gid = buf.next_undo_group_id();
    for at in 0..3 {
        let changes =
            ChangeSet::single(Edit::new(ByteIdx(at), ByteIdx(at), "x"), buf.rope()).unwrap();
        buf.commit(Transaction::new(
            changes,
            None,
            None,
            Some(gid),
            TxOrigin::InsertGroup,
        ))
        .unwrap();
    }
    // The undo records three steps under one version.
    buf.undo().unwrap();
    let undo_version = buf.version();
    // Push the first undo step out of the history.
    for _ in 0..CHANGE_HISTORY_CAP - 2 {
        let end = buf.len_bytes();
        edit(&mut buf, end, end, "a");
    }

    assert!(buf.changes_since(BufferVersion(3)).is_none());
    let rest: Vec<_> = buf.changes_since(undo_version).unwrap().collect();
    assert!(rest.iter().all(|change| change.version > undo_version));
}

#[test]
fn changes_since_is_reset_when_the_whole_text_is_replaced() {
    let mut buf = Buffer::from_text("one");
    let before = buf.version();
    edit(&mut buf, 3, 3, " two");
    let mut binary = Buffer::from_text("three");
    binary.set_binary_guard(true);
    buf.replace_from_disk(binary, None);

    assert!(buf.changes_since(before).is_none());
    assert_eq!(buf.changes_since(buf.version()).unwrap().count(), 0);
}

#[test]
fn changes_since_rebases_an_offset_to_the_current_version() {
    let mut buf = Buffer::from_text("let x = 1;\nlet y = 2;\n");
    let published = buf.version();
    // A diagnostic published for `y` at byte 15.
    let y = ByteIdx(15);
    edit(&mut buf, 0, 0, "// header\n");
    edit(&mut buf, 14, 15, "xx");

    let rebased = buf
        .changes_since(published)
        .unwrap()
        .fold(y, |pos, change| {
            change.changes.map_offset(pos, Gravity::Left)
        });
    assert_eq!(buf.rope().byte_slice(rebased.0..).char(0), 'y');
}

#[test]
fn guard_warning_formats_active_guards() {
    let mut buf = Buffer::from_text("hello");
    assert_eq!(buf.guard_warning(), None);

    buf.set_large_file_guard(true);
    assert!(buf.guard_warning().is_some_and(|w| w.contains("long line")));

    buf.set_truncated(true);
    let trunc_warn = buf.guard_warning().unwrap();
    assert!(trunc_warn.contains("truncated at 10 MiB"), "{trunc_warn}");
    assert!(trunc_warn.contains(":w <path>"), "{trunc_warn}");
    assert!(!trunc_warn.contains("long line"), "{trunc_warn}");

    buf.set_binary_guard(true);
    buf.set_encoding_lossy(true);
    let combined = buf.guard_warning().unwrap();
    assert!(combined.contains("truncated at 10 MiB"), "{combined}");
    assert!(combined.contains("binary"), "{combined}");
    assert!(combined.contains("lossy UTF-8"), "{combined}");
}

mod history_props {
    use proptest::prelude::*;

    use super::*;

    #[derive(Clone, Debug)]
    enum Op {
        Edit { at: usize, len: usize, text: String },
        Undo,
        Redo,
    }

    fn arb_op() -> impl Strategy<Value = Op> {
        prop_oneof![
            4 => (0usize..40, 0usize..4, "[a-z\\n🦀]{0,4}")
                .prop_map(|(at, len, text)| Op::Edit { at, len, text }),
            1 => Just(Op::Undo),
            1 => Just(Op::Redo),
        ]
    }

    /// Clamps `pos` down to a char boundary of `rope`.
    fn boundary(rope: &Rope, pos: usize) -> usize {
        let pos = pos.min(rope.len_bytes());
        rope.char_to_byte(rope.byte_to_char(pos))
    }

    proptest! {
        // Each case replays every version, so fewer cases keep this fast.
        #![proptest_config(ProptestConfig::with_cases(64))]

        #[test]
        fn prop_replaying_changes_from_any_version_gives_the_current_text(
            ops in prop::collection::vec(arb_op(), 0..90),
        ) {
            let mut buf = Buffer::from_text("fn main() {}\n");
            let mut texts = vec![(buf.version(), buf.rope().clone())];
            for op in ops {
                match op {
                    Op::Edit { at, len, text } => {
                        let start = boundary(buf.rope(), at);
                        let end = boundary(buf.rope(), start + len);
                        edit(&mut buf, start, end, &text);
                    }
                    Op::Undo => {
                        buf.undo().unwrap();
                    }
                    Op::Redo => {
                        buf.redo().unwrap();
                    }
                }
                if texts.last().is_none_or(|(v, _)| *v != buf.version()) {
                    texts.push((buf.version(), buf.rope().clone()));
                }
            }

            let current = buf.rope().to_string();
            let available = texts
                .into_iter()
                .filter_map(|(version, text)| replay_since(&buf, version, text))
                .inspect(|replayed| assert_eq!(replayed, &current))
                .count();
            // The latest version is always replayable (with no changes).
            prop_assert!(available >= 1);
        }
    }
}

#[test]
fn a_relative_path_is_kept_whole() {
    let mut buffer = Buffer::from_text("a");
    buffer.set_path(Some(PathBuf::from("src/a.rs")));
    let whole = std::env::current_dir().unwrap().join("src/a.rs");
    assert_eq!(buffer.path(), Some(&whole));
}

/// Regression: undo gave marks back their old places, which one added after
/// the change doesn't have: it stayed on text that has nothing to do with it.
#[test]
fn a_mark_added_after_a_change_follows_its_undo_and_redo() {
    let mut buf = Buffer::from_text("world");
    let insert = Edit::new(ByteIdx(0), ByteIdx(0), "hello ");
    let changes = ChangeSet::single(insert, buf.rope()).unwrap();
    let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
    buf.commit(tx).unwrap();
    let mark = |buf: &mut Buffer, start, end| {
        let (left, right) = (Gravity::Left, Gravity::Right);
        let (start, end) = (ByteIdx(start), Some(ByteIdx(end)));
        buf.extmarks_mut()
            .add(NamespaceId(1), start, end, left, right, None, None)
    };
    let world = mark(&mut buf, 6, 11);
    let hello = mark(&mut buf, 0, 5);
    let range = |buf: &Buffer, id| {
        let mark = buf.extmarks().get(id).unwrap();
        (mark.start.0, mark.end.unwrap().0)
    };
    buf.undo().unwrap();
    assert_eq!(range(&buf, world), (0, 5));
    assert_eq!(range(&buf, hello), (0, 0));
    buf.redo().unwrap();
    assert_eq!(range(&buf, world), (6, 11));
}
