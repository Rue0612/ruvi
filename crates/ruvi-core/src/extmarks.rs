//! Byte-anchored extmarks with Left/Right gravity and undo/redo snapshot restoration.

use std::collections::BTreeMap;

use compact_str::CompactString;

use crate::coords::ByteIdx;
use crate::tx::ChangeSet;
pub use crate::tx::Gravity;

/// Unique identifier for an [`Extmark`] within a buffer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ExtmarkId(pub u64);

/// Logical namespace identifier grouping related extmarks (e.g., diagnostics, search, DAP).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NamespaceId(pub u32);

/// A buffer annotation anchored to byte offsets with optional styling or virtual text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extmark {
    /// Unique extmark identifier.
    pub id: ExtmarkId,
    /// Namespace this extmark belongs to.
    pub ns: NamespaceId,
    /// Inclusive start byte offset.
    pub start: ByteIdx,
    /// Optional exclusive end byte offset (`end >= start`).
    pub end: Option<ByteIdx>,
    /// Gravity for `start`.
    pub start_gravity: Gravity,
    /// Gravity for `end`.
    pub end_gravity: Gravity,
    /// Optional highlight group name.
    pub hl_group: Option<CompactString>,
    /// Optional inline/EOL virtual text.
    pub virt_text: Option<CompactString>,
}

/// Snapshot of extmark byte positions captured before a transaction for exact undo/redo.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtmarkSnapshot {
    positions: Vec<(ExtmarkId, ByteIdx, Option<ByteIdx>)>,
}

impl ExtmarkSnapshot {
    /// Returns the number of extmark positions stored in this snapshot.
    #[must_use]
    pub fn len(&self) -> usize {
        self.positions.len()
    }

    /// Returns `true` if this snapshot contains no extmarks.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    /// Returns the raw `(ExtmarkId, start, end)` tuples recorded in this snapshot.
    #[must_use]
    pub fn positions(&self) -> &[(ExtmarkId, ByteIdx, Option<ByteIdx>)] {
        &self.positions
    }

    /// Reconstructs an [`ExtmarkSnapshot`] from persisted position tuples.
    #[must_use]
    pub fn from_positions(positions: Vec<(ExtmarkId, ByteIdx, Option<ByteIdx>)>) -> Self {
        Self { positions }
    }
}

/// Storage and adjustment engine for all extmarks in a [`crate::buffer::Buffer`].
#[derive(Clone, Debug, Default)]
pub struct ExtmarkStore {
    next_id: u64,
    marks: BTreeMap<ExtmarkId, Extmark>,
}

impl ExtmarkStore {
    /// Creates an empty [`ExtmarkStore`].
    #[must_use]
    pub const fn new() -> Self {
        Self {
            next_id: 1,
            marks: BTreeMap::new(),
        }
    }

    /// Inserts a new extmark and returns its allocated [`ExtmarkId`].
    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors Extmark fields directly for public insertion API"
    )]
    pub fn add(
        &mut self,
        ns: NamespaceId,
        start: ByteIdx,
        end: Option<ByteIdx>,
        start_gravity: Gravity,
        end_gravity: Gravity,
        hl_group: Option<CompactString>,
        virt_text: Option<CompactString>,
    ) -> ExtmarkId {
        let id = ExtmarkId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        let clamped_end = end.map(|e| ByteIdx(e.0.max(start.0)));
        self.marks.insert(
            id,
            Extmark {
                id,
                ns,
                start,
                end: clamped_end,
                start_gravity,
                end_gravity,
                hl_group,
                virt_text,
            },
        );
        id
    }

    /// Inserts or updates a pre-built [`Extmark`], advancing the ID allocator if needed.
    pub fn insert(&mut self, mut mark: Extmark) -> ExtmarkId {
        if mark.id.0 == 0 {
            mark.id = ExtmarkId(self.next_id);
        }
        if mark.id.0 >= self.next_id {
            self.next_id = mark.id.0.saturating_add(1);
        }
        if let Some(end) = mark.end
            && end < mark.start
        {
            mark.end = Some(mark.start);
        }
        let id = mark.id;
        self.marks.insert(id, mark);
        id
    }

    /// Removes an extmark by ID, returning it if present.
    pub fn remove(&mut self, id: ExtmarkId) -> Option<Extmark> {
        self.marks.remove(&id)
    }

    /// Removes all extmarks belonging to `ns`.
    pub fn clear_namespace(&mut self, ns: NamespaceId) {
        self.marks.retain(|_, mark| mark.ns != ns);
    }

    /// Returns a reference to an extmark by ID.
    #[must_use]
    pub fn get(&self, id: ExtmarkId) -> Option<&Extmark> {
        self.marks.get(&id)
    }

    /// Iterates over all extmarks in ID order.
    pub fn iter(&self) -> impl Iterator<Item = &Extmark> {
        self.marks.values()
    }

    /// Iterates over all extmarks in a given namespace.
    pub fn in_namespace(&self, ns: NamespaceId) -> impl Iterator<Item = &Extmark> {
        self.marks.values().filter(move |m| m.ns == ns)
    }

    /// Returns the number of stored extmarks.
    #[must_use]
    pub fn len(&self) -> usize {
        self.marks.len()
    }

    /// Returns `true` if there are no extmarks stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.marks.is_empty()
    }

    /// Captures a position snapshot of all currently stored extmarks.
    #[must_use]
    pub fn capture_snapshot(&self) -> ExtmarkSnapshot {
        let positions = self
            .marks
            .values()
            .map(|m| (m.id, m.start, m.end))
            .collect();
        ExtmarkSnapshot { positions }
    }

    /// Restores extmark byte positions from a previously captured [`ExtmarkSnapshot`].
    pub fn restore(&mut self, snapshot: &ExtmarkSnapshot) {
        for &(id, start, end) in &snapshot.positions {
            if let Some(mark) = self.marks.get_mut(&id) {
                mark.start = start;
                mark.end = end;
            }
        }
    }

    /// Shifts all extmarks across `changes` and returns the pre-edit [`ExtmarkSnapshot`].
    ///
    /// Each endpoint moves with [`ChangeSet::map_offset`] under its own gravity;
    /// the end is then clamped so it never precedes the start.
    pub fn apply_changes(&mut self, changes: &ChangeSet) -> ExtmarkSnapshot {
        let snapshot = self.capture_snapshot();
        if changes.is_empty() || self.marks.is_empty() {
            return snapshot;
        }

        for mark in self.marks.values_mut() {
            mark.start = changes.map_offset(mark.start, mark.start_gravity);
            mark.end = mark
                .end
                .map(|end| changes.map_offset(end, mark.end_gravity).max(mark.start));
        }

        snapshot
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::tx::Edit;

    #[test]
    fn gravity_at_insertion_and_replacement_boundaries() {
        let mut store = ExtmarkStore::new();
        let ns = NamespaceId(1);
        let left_id = store.add(
            ns,
            ByteIdx(5),
            None,
            Gravity::Left,
            Gravity::Left,
            None,
            None,
        );
        let right_id = store.add(
            ns,
            ByteIdx(5),
            None,
            Gravity::Right,
            Gravity::Right,
            None,
            None,
        );
        let range_id = store.add(
            ns,
            ByteIdx(5),
            Some(ByteIdx(8)),
            Gravity::Right,
            Gravity::Left,
            Some("Search".into()),
            None,
        );

        // Pure insertion at byte 5
        let cs =
            ChangeSet::from_sorted_edits(vec![Edit::new(ByteIdx(5), ByteIdx(5), "XYZ")]).unwrap();
        let snap = store.apply_changes(&cs);

        assert_eq!(store.get(left_id).unwrap().start, ByteIdx(5));
        assert_eq!(store.get(right_id).unwrap().start, ByteIdx(8));
        // Range [5, 8) with start=Right, end=Left shifts to [8, 11)
        assert_eq!(store.get(range_id).unwrap().start, ByteIdx(8));
        assert_eq!(store.get(range_id).unwrap().end, Some(ByteIdx(11)));

        // Restore snapshot
        store.restore(&snap);
        assert_eq!(store.get(left_id).unwrap().start, ByteIdx(5));
        assert_eq!(store.get(right_id).unwrap().start, ByteIdx(5));
        assert_eq!(store.get(range_id).unwrap().start, ByteIdx(5));
        assert_eq!(store.get(range_id).unwrap().end, Some(ByteIdx(8)));
    }

    #[test]
    fn adjacent_edits_and_range_invariant() {
        let mut store = ExtmarkStore::new();
        let ns = NamespaceId(2);
        let left_id = store.add(
            ns,
            ByteIdx(2),
            None,
            Gravity::Left,
            Gravity::Left,
            None,
            None,
        );
        let right_id = store.add(
            ns,
            ByteIdx(2),
            None,
            Gravity::Right,
            Gravity::Right,
            None,
            None,
        );

        // Edit 0 deletes 0..2, Edit 1 inserts "X" at 2
        let cs = ChangeSet::from_sorted_edits(vec![
            Edit::new(ByteIdx(0), ByteIdx(2), ""),
            Edit::new(ByteIdx(2), ByteIdx(2), "X"),
        ])
        .unwrap();
        store.apply_changes(&cs);

        assert_eq!(store.get(left_id).unwrap().start, ByteIdx(0));
        assert_eq!(store.get(right_id).unwrap().start, ByteIdx(1));
    }

    /// The per-edit algorithm `apply_changes` used before it moved onto
    /// `ChangeSet::map_offset`, kept as an oracle: shift through each edit in
    /// reverse order and clamp the end after every step.
    fn reference_shift(
        mark: (usize, usize),
        gravities: (Gravity, Gravity),
        edits: &[Edit],
    ) -> (usize, usize) {
        fn shift(pos: usize, gravity: Gravity, edit: &Edit) -> usize {
            let (s, e, new_len) = (edit.start.0, edit.old_end.0, edit.replacement.len());
            let at_start = || match gravity {
                Gravity::Left => s,
                Gravity::Right => s + new_len,
            };
            if pos < s {
                pos
            } else if pos > e {
                pos - e + s + new_len
            } else if s == e {
                at_start()
            } else if pos == s {
                s
            } else if pos == e {
                s + new_len
            } else {
                at_start()
            }
        }
        let (mut start, mut end) = mark;
        for edit in edits.iter().rev().filter(|e| !e.is_no_op()) {
            start = shift(start, gravities.0, edit);
            end = shift(end, gravities.1, edit).max(start);
        }
        (start, end)
    }

    proptest! {
        #[test]
        fn prop_extmark_range_and_snapshot_invariants(
            len in 1usize..64,
            s1 in 0usize..64,
            e1 in 0usize..64,
            rep in "\\PC{0,10}",
            m_start in 0usize..64,
            m_end in 0usize..64,
            g_left in any::<bool>(),
            g_right in any::<bool>(),
        ) {
            let s = s1.min(len);
            let e = e1.min(len);
            let (s, e) = if s <= e { (s, e) } else { (e, s) };

            let ms = m_start.min(len);
            let me = m_end.min(len);
            let (ms, me) = if ms <= me { (ms, me) } else { (me, ms) };

            let sg = if g_left { Gravity::Left } else { Gravity::Right };
            let eg = if g_right { Gravity::Left } else { Gravity::Right };

            let mut store = ExtmarkStore::new();
            let id = store.add(NamespaceId(1), ByteIdx(ms), Some(ByteIdx(me)), sg, eg, None, None);

            let cs = ChangeSet::from_sorted_edits(vec![Edit::new(ByteIdx(s), ByteIdx(e), rep.clone())]).unwrap();
            let snap = store.apply_changes(&cs);

            let new_len = len - (e - s) + rep.len();
            let mark = store.get(id).unwrap();
            prop_assert!(mark.start.0 <= new_len);
            let end_val = mark.end.unwrap().0;
            prop_assert!(end_val <= new_len);
            prop_assert!(mark.start.0 <= end_val);

            store.restore(&snap);
            let restored = store.get(id).unwrap();
            prop_assert_eq!(restored.start, ByteIdx(ms));
            prop_assert_eq!(restored.end, Some(ByteIdx(me)));
        }
        #[test]
        fn prop_apply_changes_matches_per_edit_reference(
            len in 1usize..48,
            raw_edits in prop::collection::vec((0usize..48, 0usize..48, "[a-z]{0,6}"), 0..5),
            m_start in 0usize..48,
            m_end in 0usize..48,
            g_start in any::<bool>(),
            g_end in any::<bool>(),
        ) {
            // Sorted, non-overlapping edits over an ASCII text of `len` bytes.
            let mut ranges: Vec<(usize, usize, String)> = raw_edits
                .into_iter()
                .map(|(a, b, rep)| {
                    let (a, b) = (a.min(len), b.min(len));
                    (a.min(b), a.max(b), rep)
                })
                .collect();
            ranges.sort_by_key(|(s, e, _)| (*s, *e));
            let mut edits = Vec::new();
            let mut prev_end = 0;
            for (s, e, rep) in ranges {
                if s >= prev_end {
                    prev_end = e;
                    edits.push(Edit::new(ByteIdx(s), ByteIdx(e), rep));
                }
            }
            let cs = ChangeSet::from_sorted_edits(edits).unwrap();

            let (ms, me) = (m_start.min(len), m_end.min(len));
            let (ms, me) = (ms.min(me), ms.max(me));
            let sg = if g_start { Gravity::Left } else { Gravity::Right };
            let eg = if g_end { Gravity::Left } else { Gravity::Right };

            let mut store = ExtmarkStore::new();
            let id = store.add(NamespaceId(1), ByteIdx(ms), Some(ByteIdx(me)), sg, eg, None, None);
            store.apply_changes(&cs);

            let mark = store.get(id).unwrap();
            let expected = reference_shift((ms, me), (sg, eg), cs.edits());
            prop_assert_eq!((mark.start.0, mark.end.unwrap().0), expected);
        }
    }
}
