//! Byte-anchored extmarks with Left/Right gravity and undo/redo snapshot restoration.

use std::collections::BTreeMap;

use compact_str::CompactString;

use crate::coords::ByteIdx;
use crate::tx::{ChangeSet, Edit};

/// Unique identifier for an [`Extmark`] within a buffer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ExtmarkId(pub u64);

/// Logical namespace identifier grouping related extmarks (e.g., diagnostics, search, DAP).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NamespaceId(pub u32);

/// Anchor behavior when an edit occurs directly at or across an extmark boundary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Gravity {
    /// Sticks to the left side of an insertion at the anchor byte.
    #[default]
    Left,
    /// Moves to the right side of an insertion at the anchor byte.
    Right,
}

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
    #[allow(clippy::too_many_arguments)]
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
    /// Edits are applied in reverse pre-edit order so earlier edits never invalidate
    /// the byte coordinates of later ones while producing identical results to sequential
    /// post-prior-edit shifting.
    pub fn apply_changes(&mut self, changes: &ChangeSet) -> ExtmarkSnapshot {
        let snapshot = self.capture_snapshot();
        if changes.is_empty() || self.marks.is_empty() {
            return snapshot;
        }

        for edit in changes.edits().iter().rev() {
            if edit.is_no_op() {
                continue;
            }
            for mark in self.marks.values_mut() {
                let new_start = ByteIdx(shift_offset(mark.start.0, mark.start_gravity, edit));
                let new_end = mark.end.map(|end| {
                    let shifted = shift_offset(end.0, mark.end_gravity, edit);
                    ByteIdx(shifted.max(new_start.0))
                });
                mark.start = new_start;
                mark.end = new_end;
            }
        }

        snapshot
    }
}

fn shift_offset(pos: usize, gravity: Gravity, edit: &Edit) -> usize {
    let s = edit.start.0;
    let e = edit.old_end.0;
    let new_len = edit.replacement.len();
    let old_len = e - s;
    let delta = new_len as isize - old_len as isize;

    if pos < s {
        pos
    } else if pos > e {
        (pos as isize + delta) as usize
    } else if s == e {
        match gravity {
            Gravity::Left => s,
            Gravity::Right => s + new_len,
        }
    } else if pos == s {
        s
    } else if pos == e {
        s + new_len
    } else {
        // Strictly inside replaced range (s < pos < e)
        match gravity {
            Gravity::Left => s,
            Gravity::Right => s + new_len,
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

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
    }
}
