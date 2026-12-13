//! Atomic buffer transactions, validated change sets, and Tree-sitter `InputEdit` deltas.

use ropey::Rope;
use thiserror::Error;

use crate::coords::{ByteIdx, CharIdx, TextPoint};

/// Monotonically increasing buffer revision counter.
///
/// Starts at `0` on buffer creation and increments by `1` for every committed
/// non-empty [`Transaction`], undo, or redo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BufferVersion(pub u64);

impl BufferVersion {
    /// Returns the next version (`self.0 + 1`).
    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

/// Identifier shared by consecutive Insert-mode commits that coalesce into one undo entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UndoGroupId(pub u64);

/// Origin of a [`Transaction`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TxOrigin {
    /// Direct user editing action (Normal/Visual/Ex).
    #[default]
    User,
    /// Insert-mode typing action eligible for [`UndoGroupId`] coalescing.
    InsertGroup,
    /// Transaction produced by an undo step.
    Undo,
    /// Transaction produced by a redo step.
    Redo,
    /// External reload or programmatic source (e.g., formatter, file watcher).
    External,
}

/// Errors produced when validating or applying a [`ChangeSet`] or [`Transaction`].
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum TxError {
    /// A byte offset exceeded the rope's byte length.
    #[error("byte offset {offset} is out of bounds for buffer of {len} bytes")]
    OutOfBounds {
        /// Requested byte offset.
        offset: usize,
        /// Actual buffer byte length.
        len: usize,
    },
    /// An edit range had `start > old_end`.
    #[error("invalid edit range: start ({start}) > old_end ({end})")]
    InvalidRange {
        /// Edit start byte offset.
        start: usize,
        /// Edit end byte offset.
        end: usize,
    },
    /// A byte offset landed in the middle of a multi-byte UTF-8 codepoint.
    #[error("byte offset {offset} is not on a UTF-8 character boundary")]
    InvalidCharBoundary {
        /// Offending byte offset.
        offset: usize,
    },
    /// Edits were not strictly sorted and non-overlapping.
    #[error(
        "edits must be sorted and non-overlapping (prev_end {prev_end} > next_start {next_start})"
    )]
    UnsortedOrOverlapping {
        /// End byte offset of the preceding edit.
        prev_end: usize,
        /// Start byte offset of the following edit.
        next_start: usize,
    },
}

/// A single contiguous replacement in pre-edit byte coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    /// Inclusive pre-edit start byte offset.
    pub start: ByteIdx,
    /// Exclusive pre-edit end byte offset (`start <= old_end`).
    pub old_end: ByteIdx,
    /// UTF-8 replacement text.
    pub replacement: String,
}

impl Edit {
    /// Creates a new [`Edit`].
    #[must_use]
    pub fn new(start: ByteIdx, old_end: ByteIdx, replacement: impl Into<String>) -> Self {
        Self {
            start,
            old_end,
            replacement: replacement.into(),
        }
    }

    /// Returns `true` if this edit neither deletes nor inserts any bytes.
    #[must_use]
    pub fn is_no_op(&self) -> bool {
        self.start == self.old_end && self.replacement.is_empty()
    }
}

/// Which side of an edit a position sticks to when the edit touches it.
///
/// Used by [`ChangeSet::map_offset`] and by extmarks
/// (re-exported as [`crate::extmarks::Gravity`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Gravity {
    /// Sticks to the left side of an insertion at the anchor byte.
    #[default]
    Left,
    /// Moves to the right side of an insertion at the anchor byte.
    Right,
}

/// Validated, sorted, non-overlapping sequence of [`Edit`]s in pre-edit byte coordinates.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChangeSet {
    edits: Vec<Edit>,
}

impl ChangeSet {
    /// Creates an empty [`ChangeSet`].
    #[must_use]
    pub const fn empty() -> Self {
        Self { edits: Vec::new() }
    }

    /// Validates that `edits` are sorted, non-overlapping, in bounds for `rope`,
    /// and aligned to UTF-8 character boundaries.
    pub fn from_edits(edits: Vec<Edit>, rope: &Rope) -> Result<Self, TxError> {
        let cs = Self::from_sorted_edits(edits)?;
        cs.validate_against(rope)?;
        Ok(cs)
    }

    /// Validates ordering and range consistency (`start <= old_end`, `prev.old_end <= next.start`)
    /// without checking against a specific [`Rope`].
    pub fn from_sorted_edits(edits: Vec<Edit>) -> Result<Self, TxError> {
        let mut prev_end: Option<usize> = None;
        for edit in &edits {
            if edit.start > edit.old_end {
                return Err(TxError::InvalidRange {
                    start: edit.start.0,
                    end: edit.old_end.0,
                });
            }
            if let Some(pe) = prev_end
                && pe > edit.start.0
            {
                return Err(TxError::UnsortedOrOverlapping {
                    prev_end: pe,
                    next_start: edit.start.0,
                });
            }
            prev_end = Some(edit.old_end.0);
        }
        Ok(Self { edits })
    }

    /// Creates a single-edit [`ChangeSet`] validated against `rope`.
    pub fn single(edit: Edit, rope: &Rope) -> Result<Self, TxError> {
        Self::from_edits(vec![edit], rope)
    }

    /// Validates all edit bounds and UTF-8 char boundaries against `rope`.
    pub fn validate_against(&self, rope: &Rope) -> Result<(), TxError> {
        let len = rope.len_bytes();
        let mut prev_end: Option<usize> = None;
        for edit in &self.edits {
            if edit.start > edit.old_end {
                return Err(TxError::InvalidRange {
                    start: edit.start.0,
                    end: edit.old_end.0,
                });
            }
            if let Some(pe) = prev_end
                && pe > edit.start.0
            {
                return Err(TxError::UnsortedOrOverlapping {
                    prev_end: pe,
                    next_start: edit.start.0,
                });
            }
            if edit.old_end.0 > len {
                return Err(TxError::OutOfBounds {
                    offset: edit.old_end.0,
                    len,
                });
            }
            if !is_rope_char_boundary(rope, edit.start.0) {
                return Err(TxError::InvalidCharBoundary {
                    offset: edit.start.0,
                });
            }
            if !is_rope_char_boundary(rope, edit.old_end.0) {
                return Err(TxError::InvalidCharBoundary {
                    offset: edit.old_end.0,
                });
            }
            prev_end = Some(edit.old_end.0);
        }
        Ok(())
    }

    /// Returns the validated slice of edits.
    #[must_use]
    pub fn edits(&self) -> &[Edit] {
        &self.edits
    }

    /// Returns `true` if there are zero edits or every edit is a no-op.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.edits.iter().all(Edit::is_no_op)
    }

    /// Maps a pre-edit byte offset to the matching post-edit byte offset.
    ///
    /// Offsets outside every edit keep pointing at the same text. An offset
    /// inside a replaced range, or exactly at a pure insertion, moves to the
    /// start (`Gravity::Left`) or end (`Gravity::Right`) of the replacement.
    /// The mapping is monotonic for a fixed gravity, so ordered offsets stay
    /// ordered. Cost is `O(edits)`.
    #[must_use]
    pub fn map_offset(&self, pos: ByteIdx, gravity: Gravity) -> ByteIdx {
        // Reverse order keeps the pre-edit coordinates of earlier edits valid.
        let mapped = self
            .edits
            .iter()
            .rev()
            .filter(|edit| !edit.is_no_op())
            .fold(pos.0, |pos, edit| shift_offset(pos, gravity, edit));
        ByteIdx(mapped)
    }
}

/// Sequential incremental edit descriptor compatible with `tree_sitter::InputEdit`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct InputEdit {
    /// Byte offset where the edit begins (in the post-prior-edit coordinate frame).
    pub start_byte: usize,
    /// Byte offset where the replaced span ended before this edit.
    pub old_end_byte: usize,
    /// Byte offset where the inserted span ends after this edit.
    pub new_end_byte: usize,
    /// Line/column position of `start_byte`.
    pub start_position: TextPoint,
    /// Line/column position of `old_end_byte` before this edit.
    pub old_end_position: TextPoint,
    /// Line/column position of `new_end_byte` after this edit.
    pub new_end_position: TextPoint,
}

#[cfg(feature = "treesitter")]
impl From<InputEdit> for tree_sitter::InputEdit {
    fn from(edit: InputEdit) -> Self {
        Self {
            start_byte: edit.start_byte,
            old_end_byte: edit.old_end_byte,
            new_end_byte: edit.new_end_byte,
            start_position: tree_sitter::Point {
                row: edit.start_position.row,
                column: edit.start_position.column,
            },
            old_end_position: tree_sitter::Point {
                row: edit.old_end_position.row,
                column: edit.old_end_position.column,
            },
            new_end_position: tree_sitter::Point {
                row: edit.new_end_position.row,
                column: edit.new_end_position.column,
            },
        }
    }
}

/// Atomic buffer edit transaction with cursor metadata and undo-grouping hints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transaction {
    /// Validated changes to apply.
    pub changes: ChangeSet,
    /// Optional cursor position before the transaction.
    pub cursor_before: Option<CharIdx>,
    /// Optional cursor position after the transaction.
    pub cursor_after: Option<CharIdx>,
    /// Optional Insert-mode undo group identifier.
    pub group_id: Option<UndoGroupId>,
    /// Origin of this transaction.
    pub origin: TxOrigin,
}

impl Transaction {
    /// Creates a new [`Transaction`].
    #[must_use]
    pub const fn new(
        changes: ChangeSet,
        cursor_before: Option<CharIdx>,
        cursor_after: Option<CharIdx>,
        group_id: Option<UndoGroupId>,
        origin: TxOrigin,
    ) -> Self {
        Self {
            changes,
            cursor_before,
            cursor_after,
            group_id,
            origin,
        }
    }

    /// Validates and applies this transaction atomically to `rope`, returning
    /// sequential [`InputEdit`] deltas in the post-prior-edit coordinate frame.
    pub fn apply(&self, rope: &mut Rope) -> Result<Vec<InputEdit>, TxError> {
        self.changes.validate_against(rope)?;
        if self.changes.is_empty() {
            return Ok(Vec::new());
        }

        let input_edits = self.compute_input_edits(rope);
        apply_changeset_unchecked(rope, &self.changes);
        Ok(input_edits)
    }

    /// Computes the exact inverse [`Transaction`] in post-edit byte coordinates
    /// and swaps `cursor_before` / `cursor_after`.
    pub fn invert(&self, pre_image: &Rope) -> Result<Self, TxError> {
        self.changes.validate_against(pre_image)?;

        let mut inv_edits = Vec::with_capacity(self.changes.edits().len());
        let mut cumulative_delta: isize = 0;

        for edit in self.changes.edits() {
            let inv_start = (edit.start.0.cast_signed() + cumulative_delta).cast_unsigned();
            let inv_old_end = inv_start + edit.replacement.len();
            let old_text = pre_image
                .byte_slice(edit.start.0..edit.old_end.0)
                .to_string();

            inv_edits.push(Edit {
                start: ByteIdx(inv_start),
                old_end: ByteIdx(inv_old_end),
                replacement: old_text,
            });

            let old_len = edit.old_end.0 - edit.start.0;
            cumulative_delta += edit.replacement.len().cast_signed() - old_len.cast_signed();
        }

        let inv_origin = match self.origin {
            TxOrigin::Undo => TxOrigin::Redo,
            _ => TxOrigin::Undo,
        };

        Ok(Self {
            changes: ChangeSet::from_sorted_edits(inv_edits)?,
            cursor_before: self.cursor_after,
            cursor_after: self.cursor_before,
            group_id: self.group_id,
            origin: inv_origin,
        })
    }

    /// Computes sequential [`InputEdit`] deltas for `self.changes` relative to `pre_image`.
    ///
    /// Each emitted [`InputEdit`] `i` is expressed in the coordinate frame produced
    /// after applying edits `0..i` sequentially.
    #[must_use]
    pub fn compute_input_edits(&self, pre_image: &Rope) -> Vec<InputEdit> {
        if self.changes.validate_against(pre_image).is_err() {
            return Vec::new();
        }

        let mut working_rope = pre_image.clone();
        let mut out = Vec::with_capacity(self.changes.edits().len());
        let mut cumulative_delta: isize = 0;

        for edit in self.changes.edits() {
            if edit.is_no_op() {
                continue;
            }

            let start_byte = (edit.start.0.cast_signed() + cumulative_delta).cast_unsigned();
            let old_end_byte = (edit.old_end.0.cast_signed() + cumulative_delta).cast_unsigned();
            let new_end_byte = start_byte + edit.replacement.len();

            let start_position = byte_to_text_point(&working_rope, start_byte);
            let old_end_position = byte_to_text_point(&working_rope, old_end_byte);

            let start_char = working_rope.byte_to_char(start_byte);
            let old_end_char = working_rope.byte_to_char(old_end_byte);
            if start_char < old_end_char {
                working_rope.remove(start_char..old_end_char);
            }
            if !edit.replacement.is_empty() {
                working_rope.insert(start_char, &edit.replacement);
            }

            let new_end_position = byte_to_text_point(&working_rope, new_end_byte);

            out.push(InputEdit {
                start_byte,
                old_end_byte,
                new_end_byte,
                start_position,
                old_end_position,
                new_end_position,
            });

            let old_len = edit.old_end.0 - edit.start.0;
            cumulative_delta += edit.replacement.len().cast_signed() - old_len.cast_signed();
        }

        out
    }
}

/// Shifts `pos` across a single `edit` whose coordinates `pos` shares.
fn shift_offset(pos: usize, gravity: Gravity, edit: &Edit) -> usize {
    let start = edit.start.0;
    let old_end = edit.old_end.0;
    let new_end = start + edit.replacement.len();

    if pos < start {
        pos
    } else if pos > old_end {
        pos - old_end + new_end
    } else if start == old_end {
        // Pure insertion at `pos`: gravity decides the side.
        match gravity {
            Gravity::Left => start,
            Gravity::Right => new_end,
        }
    } else if pos == start {
        start
    } else if pos == old_end {
        new_end
    } else {
        // Strictly inside the replaced range.
        match gravity {
            Gravity::Left => start,
            Gravity::Right => new_end,
        }
    }
}

/// Applies an already-validated [`ChangeSet`] in reverse edit order so earlier
/// pre-edit offsets stay valid without shifting.
pub(crate) fn apply_changeset_unchecked(rope: &mut Rope, changes: &ChangeSet) {
    for edit in changes.edits().iter().rev() {
        if edit.is_no_op() {
            continue;
        }
        let start_char = rope.byte_to_char(edit.start.0);
        let old_end_char = rope.byte_to_char(edit.old_end.0);
        if start_char < old_end_char {
            rope.remove(start_char..old_end_char);
        }
        if !edit.replacement.is_empty() {
            rope.insert(start_char, &edit.replacement);
        }
    }
}

/// Returns `true` iff `byte_idx <= rope.len_bytes()` and `byte_idx` lies on a
/// UTF-8 character boundary.
#[must_use]
pub fn is_rope_char_boundary(rope: &Rope, byte_idx: usize) -> bool {
    if byte_idx > rope.len_bytes() {
        return false;
    }
    if byte_idx == 0 || byte_idx == rope.len_bytes() {
        return true;
    }
    let (chunk, chunk_start, _, _) = rope.chunk_at_byte(byte_idx);
    chunk.is_char_boundary(byte_idx - chunk_start)
}

/// Converts a valid byte offset in `rope` into a [`TextPoint`] `(row, byte_col)`.
#[must_use]
pub fn byte_to_text_point(rope: &Rope, byte_idx: usize) -> TextPoint {
    let clamped = byte_idx.min(rope.len_bytes());
    let row = rope.byte_to_line(clamped);
    let line_start = rope.line_to_byte(row);
    TextPoint {
        row,
        column: clamped - line_start,
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use ropey::Rope;

    use super::*;

    #[test]
    fn rejects_invalid_bounds_overlap_and_mid_codepoint() {
        let mut rope = Rope::from_str("a🦀b\n");
        // '🦀' occupies bytes 1..5
        assert_eq!(
            ChangeSet::from_edits(vec![Edit::new(ByteIdx(2), ByteIdx(3), "x")], &rope),
            Err(TxError::InvalidCharBoundary { offset: 2 })
        );
        assert_eq!(
            ChangeSet::from_edits(vec![Edit::new(ByteIdx(1), ByteIdx(4), "x")], &rope),
            Err(TxError::InvalidCharBoundary { offset: 4 })
        );
        assert_eq!(
            ChangeSet::from_edits(vec![Edit::new(ByteIdx(0), ByteIdx(100), "x")], &rope),
            Err(TxError::OutOfBounds {
                offset: 100,
                len: 7
            })
        );
        assert_eq!(
            ChangeSet::from_edits(vec![Edit::new(ByteIdx(5), ByteIdx(1), "x")], &rope),
            Err(TxError::InvalidRange { start: 5, end: 1 })
        );
        assert_eq!(
            ChangeSet::from_edits(
                vec![
                    Edit::new(ByteIdx(1), ByteIdx(5), "x"),
                    Edit::new(ByteIdx(4), ByteIdx(6), "y"),
                ],
                &rope,
            ),
            Err(TxError::UnsortedOrOverlapping {
                prev_end: 5,
                next_start: 4,
            })
        );

        // Failing apply leaves rope completely untouched
        let bad_tx = Transaction::new(
            ChangeSet::from_sorted_edits(vec![Edit::new(ByteIdx(2), ByteIdx(5), "x")]).unwrap(),
            None,
            None,
            None,
            TxOrigin::User,
        );
        assert!(bad_tx.apply(&mut rope).is_err());
        assert_eq!(rope.to_string(), "a🦀b\n");
    }

    #[test]
    fn multi_edit_input_edits_and_invert() {
        let mut rope = Rope::from_str("hello\nworld\nfoo");
        // Replace "hello" (0..5) -> "hi", replace "foo" (12..15) -> "foobar\nbaz"
        let cs = ChangeSet::from_edits(
            vec![
                Edit::new(ByteIdx(0), ByteIdx(5), "hi"),
                Edit::new(ByteIdx(12), ByteIdx(15), "foobar\nbaz"),
            ],
            &rope,
        )
        .unwrap();
        let tx = Transaction::new(
            cs,
            Some(CharIdx(0)),
            Some(CharIdx(19)),
            None,
            TxOrigin::User,
        );
        let pre = rope.clone();
        let inv = tx.invert(&pre).unwrap();
        let input_edits = tx.apply(&mut rope).unwrap();

        assert_eq!(rope.to_string(), "hi\nworld\nfoobar\nbaz");
        assert_eq!(input_edits.len(), 2);
        // Edit 0: (0..5 -> 0..2), line 0 col 0..5 -> 0..2
        assert_eq!(input_edits[0].start_byte, 0);
        assert_eq!(input_edits[0].old_end_byte, 5);
        assert_eq!(input_edits[0].new_end_byte, 2);
        assert_eq!(input_edits[0].start_position, TextPoint::new(0, 0));
        assert_eq!(input_edits[0].old_end_position, TextPoint::new(0, 5));
        assert_eq!(input_edits[0].new_end_position, TextPoint::new(0, 2));

        // Edit 1 in post-edit-0 frame: shifted by -3 => 9..12 -> 9..19, row 2 col 0..3 -> row 3 col 3
        assert_eq!(input_edits[1].start_byte, 9);
        assert_eq!(input_edits[1].old_end_byte, 12);
        assert_eq!(input_edits[1].new_end_byte, 19);
        assert_eq!(input_edits[1].start_position, TextPoint::new(2, 0));
        assert_eq!(input_edits[1].old_end_position, TextPoint::new(2, 3));
        assert_eq!(input_edits[1].new_end_position, TextPoint::new(3, 3));

        inv.apply(&mut rope).unwrap();
        assert_eq!(rope.to_string(), pre.to_string());
        assert_eq!(inv.cursor_before, Some(CharIdx(19)));
        assert_eq!(inv.cursor_after, Some(CharIdx(0)));
    }

    #[cfg(feature = "treesitter")]
    #[test]
    fn converts_to_tree_sitter_input_edit() {
        let ie = InputEdit {
            start_byte: 2,
            old_end_byte: 5,
            new_end_byte: 9,
            start_position: TextPoint::new(0, 2),
            old_end_position: TextPoint::new(0, 5),
            new_end_position: TextPoint::new(1, 3),
        };
        let ts_ie: tree_sitter::InputEdit = ie.into();
        assert_eq!(ts_ie.start_byte, 2);
        assert_eq!(ts_ie.old_end_byte, 5);
        assert_eq!(ts_ie.new_end_byte, 9);
        assert_eq!(
            ts_ie.start_position,
            tree_sitter::Point { row: 0, column: 2 }
        );
        assert_eq!(
            ts_ie.old_end_position,
            tree_sitter::Point { row: 0, column: 5 }
        );
        assert_eq!(
            ts_ie.new_end_position,
            tree_sitter::Point { row: 1, column: 3 }
        );
    }

    fn arb_text_and_edits() -> impl Strategy<Value = (String, Vec<(usize, usize, String)>)> {
        "\\PC{0,80}".prop_flat_map(|s| {
            let boundaries: Vec<usize> = s
                .char_indices()
                .map(|(i, _)| i)
                .chain(std::iter::once(s.len()))
                .collect();
            let count = boundaries.len();
            let edits_strat = prop::collection::vec((0..count, 0..count, "\\PC{0,12}"), 0..6);
            (Just(s), Just(boundaries), edits_strat).prop_map(|(s, b, raw)| {
                let mut pairs: Vec<(usize, usize, String)> = raw
                    .into_iter()
                    .map(|(i, j, rep)| {
                        let (lo, hi) = if i <= j { (b[i], b[j]) } else { (b[j], b[i]) };
                        (lo, hi, rep)
                    })
                    .collect();
                pairs.sort_by_key(|(start, end, _)| (*start, *end));
                // Filter to strictly non-overlapping sorted edits
                let mut filtered = Vec::new();
                let mut prev_end = 0usize;
                for (start, end, rep) in pairs {
                    if start >= prev_end {
                        prev_end = end;
                        filtered.push((start, end, rep));
                    }
                }
                (s, filtered)
            })
        })
    }

    #[test]
    fn map_offset_follows_gravity_at_edit_boundaries() {
        let rope = Rope::from_str("hello world");
        // Replace "hello" with "hi" and insert "!" at the end.
        let cs = ChangeSet::from_edits(
            vec![
                Edit::new(ByteIdx(0), ByteIdx(5), "hi"),
                Edit::new(ByteIdx(11), ByteIdx(11), "!"),
            ],
            &rope,
        )
        .unwrap();
        let map = |pos, gravity| cs.map_offset(ByteIdx(pos), gravity).0;

        // Before, inside and after the replacement.
        assert_eq!(map(0, Gravity::Left), 0);
        assert_eq!(map(0, Gravity::Right), 0);
        assert_eq!(map(3, Gravity::Left), 0);
        assert_eq!(map(3, Gravity::Right), 2);
        assert_eq!(map(5, Gravity::Left), 2);
        // Untouched text shifts by the replacement's delta (-3).
        assert_eq!(map(6, Gravity::Left), 3);
        // Pure insertion at the anchor: gravity picks the side.
        assert_eq!(map(11, Gravity::Left), 8);
        assert_eq!(map(11, Gravity::Right), 9);
    }

    #[test]
    fn map_offset_of_empty_change_set_is_identity() {
        let cs = ChangeSet::empty();
        assert_eq!(cs.map_offset(ByteIdx(7), Gravity::Right), ByteIdx(7));
    }

    /// Builds a validated change set and its post-edit text.
    fn change_set_and_post_text(
        text: &str,
        raw_edits: Vec<(usize, usize, String)>,
    ) -> (ChangeSet, String) {
        let rope = Rope::from_str(text);
        let edits = raw_edits
            .into_iter()
            .map(|(s, e, rep)| Edit::new(ByteIdx(s), ByteIdx(e), rep))
            .collect();
        let cs = ChangeSet::from_edits(edits, &rope).unwrap();
        let mut post = rope;
        apply_changeset_unchecked(&mut post, &cs);
        (cs, post.to_string())
    }

    proptest! {
        #[test]
        fn prop_map_offset_keeps_untouched_text_order_and_bounds(
            (text, raw_edits) in arb_text_and_edits(),
            right in any::<bool>(),
        ) {
            let (cs, post) = change_set_and_post_text(&text, raw_edits);
            let gravity = if right { Gravity::Right } else { Gravity::Left };
            let boundaries: Vec<usize> = text
                .char_indices()
                .map(|(i, _)| i)
                .chain(std::iter::once(text.len()))
                .collect();

            let mut prev = 0usize;
            for &pos in &boundaries {
                let mapped = cs.map_offset(ByteIdx(pos), gravity).0;
                // Stays in bounds, on a char boundary, and in order.
                prop_assert!(mapped <= post.len());
                prop_assert!(post.is_char_boundary(mapped));
                prop_assert!(mapped >= prev);
                prev = mapped;

                // A position no edit touches still points at the same text.
                let touched = cs
                    .edits()
                    .iter()
                    .filter(|e| !e.is_no_op())
                    .any(|e| e.start.0 <= pos && pos <= e.old_end.0);
                if !touched {
                    let next_edit = cs
                        .edits()
                        .iter()
                        .filter(|e| !e.is_no_op())
                        .map(|e| e.start.0)
                        .find(|&start| start > pos)
                        .unwrap_or(text.len());
                    let untouched = &text[pos..next_edit];
                    prop_assert!(post[mapped..].starts_with(untouched));
                }
            }
        }

        #[test]
        fn prop_map_offset_sends_edit_ends_to_replacement_ends(
            (text, raw_edits) in arb_text_and_edits(),
        ) {
            let (cs, post) = change_set_and_post_text(&text, raw_edits);
            let edits: Vec<&Edit> = cs.edits().iter().filter(|e| !e.is_no_op()).collect();
            for (i, edit) in edits.iter().enumerate() {
                // Edits that touch a neighbour share a boundary byte, which maps
                // to one side of both replacements; only isolated edits apply.
                let touches_next = edits.get(i + 1).is_some_and(|next| next.start == edit.old_end);
                let touches_prev = i > 0 && edits[i - 1].old_end == edit.start;
                if touches_next || touches_prev {
                    continue;
                }
                let start = cs.map_offset(edit.start, Gravity::Left).0;
                let end = cs.map_offset(edit.old_end, Gravity::Right).0;
                prop_assert_eq!(&post[start..end], edit.replacement.as_str());
            }
        }
    }

    proptest! {
        #[test]
        fn prop_transaction_invert_roundtrip_and_sequential_input_edits(
            (text, raw_edits) in arb_text_and_edits(),
            c_before in 0usize..100,
            c_after in 0usize..100,
        ) {
            let pre_rope = Rope::from_str(&text);
            let edits: Vec<Edit> = raw_edits
                .into_iter()
                .map(|(s, e, rep)| Edit::new(ByteIdx(s), ByteIdx(e), rep))
                .collect();
            let cs = ChangeSet::from_edits(edits, &pre_rope).unwrap();
            let tx = Transaction::new(
                cs,
                Some(CharIdx(c_before)),
                Some(CharIdx(c_after)),
                None,
                TxOrigin::User,
            );

            let inv = tx.invert(&pre_rope).unwrap();
            let input_edits = tx.compute_input_edits(&pre_rope);

            // Apply transaction to working rope
            let mut post_rope = pre_rope.clone();
            let applied_edits = tx.apply(&mut post_rope).unwrap();
            prop_assert_eq!(&input_edits, &applied_edits);

            // Verify sequential InputEdits reproduce identical post_rope when applied one by one
            let mut seq_rope = pre_rope.clone();
            let mut non_noop_replacements: Vec<&str> = tx
                .changes
                .edits()
                .iter()
                .filter(|e| !e.is_no_op())
                .map(|e| e.replacement.as_str())
                .collect();
            prop_assert_eq!(input_edits.len(), non_noop_replacements.len());

            for (ie, rep) in input_edits.iter().zip(non_noop_replacements.drain(..)) {
                prop_assert_eq!(byte_to_text_point(&seq_rope, ie.start_byte), ie.start_position);
                prop_assert_eq!(byte_to_text_point(&seq_rope, ie.old_end_byte), ie.old_end_position);

                let sc = seq_rope.byte_to_char(ie.start_byte);
                let ec = seq_rope.byte_to_char(ie.old_end_byte);
                seq_rope.remove(sc..ec);
                seq_rope.insert(sc, rep);

                prop_assert_eq!(ie.new_end_byte, ie.start_byte + rep.len());
                prop_assert_eq!(byte_to_text_point(&seq_rope, ie.new_end_byte), ie.new_end_position);
            }
            prop_assert_eq!(seq_rope.to_string(), post_rope.to_string());

            // Invert restores exact pre-image and swaps cursors
            prop_assert_eq!(inv.cursor_before, Some(CharIdx(c_after)));
            prop_assert_eq!(inv.cursor_after, Some(CharIdx(c_before)));
            let mut restored = post_rope.clone();
            inv.apply(&mut restored).unwrap();
            prop_assert_eq!(restored.to_string(), pre_rope.to_string());
        }
    }
}
