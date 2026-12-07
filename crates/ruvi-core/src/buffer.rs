//! Text buffer wrapping `ropey::Rope` with versioning, undo/redo coalescing, and safety flags.

use std::path::PathBuf;

use compact_str::CompactString;
use ropey::{Rope, RopeSlice};

use crate::coords::{BufferRow, ByteIdx, CharIdx, Utf16Col, byte_to_utf16_col, utf16_col_to_byte};
use crate::extmarks::{ExtmarkSnapshot, ExtmarkStore};
use crate::tx::{
    BufferVersion, InputEdit, Transaction, TxError, TxOrigin, UndoGroupId,
    apply_changeset_unchecked,
};

/// Line ending style detected on load and preserved on save.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LineEnding {
    /// Unix line feed (`\n`).
    #[default]
    Lf,
    /// Windows carriage return + line feed (`\r\n`).
    CrLf,
}

/// Unique POSIX file identity `(st_dev, st_ino)` used for symlink deduplication.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FileIdentity {
    /// Device ID (`st_dev`).
    pub dev: u64,
    /// Inode number (`st_ino`).
    pub ino: u64,
}

/// Result returned from [`Buffer::undo`] or [`Buffer::redo`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UndoOutcome {
    /// Sequential [`InputEdit`] deltas emitted by the undo/redo operations.
    pub input_edits: Vec<InputEdit>,
    /// Target cursor position to restore after the undo/redo, if recorded.
    pub cursor: Option<CharIdx>,
}

/// Single entry on the undo or redo stack (potentially coalescing multiple Insert-mode commits).
#[derive(Clone, Debug)]
struct UndoEntry {
    /// Inverse transactions in chronological commit order (iterated in reverse on undo/redo).
    inverses: Vec<Transaction>,
    /// Extmark positions before the first step of this entry.
    extmarks_before: ExtmarkSnapshot,
    /// Group ID if created by Insert-mode typing.
    group_id: Option<UndoGroupId>,
    /// Origin of the entry.
    origin: TxOrigin,
    /// Cursor position prior to the first step of this entry.
    cursor_before: Option<CharIdx>,
    /// Cursor position after the last step of this entry.
    cursor_after: Option<CharIdx>,
    /// Clean/dirty state ID before this entry.
    state_before: u64,
    /// Clean/dirty state ID after this entry.
    state_after: u64,
}

/// A text buffer backed by [`ropey::Rope`], carrying versioning, extmarks,
/// undo/redo history, and file/safety metadata.
#[derive(Clone, Debug)]
pub struct Buffer {
    rope: Rope,
    version: BufferVersion,
    extmarks: ExtmarkStore,
    path: Option<PathBuf>,
    line_ending: LineEnding,
    encoding_lossy: bool,
    has_bom: bool,
    readonly: bool,
    large_file_guard: bool,
    binary_guard: bool,
    file_identity: Option<FileIdentity>,
    filetype: Option<CompactString>,
    undo_stack: Vec<UndoEntry>,
    redo_stack: Vec<UndoEntry>,
    current_state_id: u64,
    saved_state_id: Option<u64>,
    next_state_id: u64,
    next_undo_group: u64,
}

impl Default for Buffer {
    fn default() -> Self {
        Self::new()
    }
}

impl Buffer {
    /// Creates a new empty scratch buffer at [`BufferVersion`]`(0)`.
    #[must_use]
    pub fn new() -> Self {
        Self::from_rope(Rope::new())
    }

    /// Creates a buffer initialized from a UTF-8 string.
    #[must_use]
    pub fn from_text(text: &str) -> Self {
        Self::from_rope(Rope::from_str(text))
    }

    /// Creates a buffer wrapping an existing [`Rope`].
    #[must_use]
    pub fn from_rope(rope: Rope) -> Self {
        Self {
            rope,
            version: BufferVersion(0),
            extmarks: ExtmarkStore::new(),
            path: None,
            line_ending: LineEnding::Lf,
            encoding_lossy: false,
            has_bom: false,
            readonly: false,
            large_file_guard: false,
            binary_guard: false,
            file_identity: None,
            filetype: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            current_state_id: 0,
            saved_state_id: Some(0),
            next_state_id: 1,
            next_undo_group: 1,
        }
    }

    /// Returns a reference to the underlying [`Rope`].
    ///
    /// Cloning the returned `Rope` is `O(1)` via structural sharing.
    #[must_use]
    pub const fn rope(&self) -> &Rope {
        &self.rope
    }

    /// Returns the current [`BufferVersion`].
    #[must_use]
    pub const fn version(&self) -> BufferVersion {
        self.version
    }

    /// Returns a shared reference to the buffer's [`ExtmarkStore`].
    #[must_use]
    pub const fn extmarks(&self) -> &ExtmarkStore {
        &self.extmarks
    }

    /// Returns a mutable reference to the buffer's [`ExtmarkStore`].
    pub const fn extmarks_mut(&mut self) -> &mut ExtmarkStore {
        &mut self.extmarks
    }

    /// Returns the bound file path, if any.
    #[must_use]
    pub fn path(&self) -> Option<&PathBuf> {
        self.path.as_ref()
    }

    /// Sets the bound file path.
    pub fn set_path(&mut self, path: Option<PathBuf>) {
        self.path = path;
    }

    /// Returns the detected or configured [`LineEnding`].
    #[must_use]
    pub const fn line_ending(&self) -> LineEnding {
        self.line_ending
    }

    /// Sets the [`LineEnding`] used when saving.
    pub const fn set_line_ending(&mut self, line_ending: LineEnding) {
        self.line_ending = line_ending;
    }

    /// Returns `true` if the buffer was decoded lossily from non-UTF-8 bytes.
    #[must_use]
    pub const fn encoding_lossy(&self) -> bool {
        self.encoding_lossy
    }

    /// Sets the `encoding_lossy` flag.
    pub const fn set_encoding_lossy(&mut self, lossy: bool) {
        self.encoding_lossy = lossy;
    }

    /// Returns `true` if a leading UTF-8 BOM (`\u{FEFF}`) was stripped on load.
    #[must_use]
    pub const fn has_bom(&self) -> bool {
        self.has_bom
    }

    /// Sets whether a UTF-8 BOM should be written on save.
    pub const fn set_has_bom(&mut self, has_bom: bool) {
        self.has_bom = has_bom;
    }

    /// Returns `true` if the buffer is marked read-only (e.g., lossy encoding or safety guard).
    #[must_use]
    pub const fn readonly(&self) -> bool {
        self.readonly
    }

    /// Sets the `readonly` flag.
    pub const fn set_readonly(&mut self, readonly: bool) {
        self.readonly = readonly;
    }

    /// Returns `true` if the buffer triggered the large-file/long-line safety guard.
    #[must_use]
    pub const fn large_file_guard(&self) -> bool {
        self.large_file_guard
    }

    /// Sets the `large_file_guard` flag.
    pub const fn set_large_file_guard(&mut self, guarded: bool) {
        self.large_file_guard = guarded;
    }

    /// Returns `true` if NUL bytes triggered the binary-file safety guard.
    #[must_use]
    pub const fn binary_guard(&self) -> bool {
        self.binary_guard
    }

    /// Sets the `binary_guard` flag.
    pub const fn set_binary_guard(&mut self, guarded: bool) {
        self.binary_guard = guarded;
    }

    /// Returns the POSIX `(dev, ino)` identity of the backing file, if known.
    #[must_use]
    pub const fn file_identity(&self) -> Option<FileIdentity> {
        self.file_identity
    }

    /// Sets the POSIX `(dev, ino)` identity.
    pub const fn set_file_identity(&mut self, identity: Option<FileIdentity>) {
        self.file_identity = identity;
    }

    /// Returns the buffer's filetype, if set.
    #[must_use]
    pub fn filetype(&self) -> Option<&str> {
        self.filetype.as_deref()
    }

    /// Sets the buffer's filetype.
    pub fn set_filetype(&mut self, filetype: Option<CompactString>) {
        self.filetype = filetype;
    }

    /// Returns `true` if the buffer has unsaved modifications relative to its last save/load point.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.saved_state_id != Some(self.current_state_id)
    }

    /// Marks the current buffer state as saved/clean.
    pub fn mark_saved(&mut self) {
        self.saved_state_id = Some(self.current_state_id);
    }

    /// Returns the total byte length of the buffer.
    #[must_use]
    pub fn len_bytes(&self) -> usize {
        self.rope.len_bytes()
    }

    /// Returns the total Unicode scalar (`char`) count of the buffer.
    #[must_use]
    pub fn len_chars(&self) -> usize {
        self.rope.len_chars()
    }

    /// Returns the total number of lines in the buffer.
    #[must_use]
    pub fn len_lines(&self) -> usize {
        self.rope.len_lines()
    }

    /// Returns a slice for `row`, or `None` if `row` is out of bounds.
    #[must_use]
    pub fn line(&self, row: BufferRow) -> Option<RopeSlice<'_>> {
        if row.0 < self.rope.len_lines() {
            Some(self.rope.line(row.0))
        } else {
            None
        }
    }

    /// Converts a byte column offset on `row` to a [`Utf16Col`], clamping safely.
    #[must_use]
    pub fn byte_to_utf16_col(&self, row: BufferRow, byte_col: usize) -> Utf16Col {
        let Some(slice) = self.line(row) else {
            return Utf16Col(0);
        };
        byte_to_utf16_col(slice, byte_col)
    }

    /// Converts a [`Utf16Col`] on `row` to a [`ByteIdx`], clamping safely.
    #[must_use]
    pub fn utf16_col_to_byte(&self, row: BufferRow, utf16_col: Utf16Col) -> ByteIdx {
        let Some(slice) = self.line(row) else {
            return ByteIdx(0);
        };
        utf16_col_to_byte(slice, utf16_col)
    }

    /// Allocates a fresh [`UndoGroupId`] for a new Insert-mode editing session.
    pub const fn next_undo_group_id(&mut self) -> UndoGroupId {
        let id = UndoGroupId(self.next_undo_group);
        self.next_undo_group = self.next_undo_group.saturating_add(1);
        id
    }

    /// Returns `true` if there is at least one entry on the undo stack.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    /// Returns `true` if there is at least one entry on the redo stack.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Returns the number of undo entries currently stacked.
    #[must_use]
    pub fn undo_depth(&self) -> usize {
        self.undo_stack.len()
    }

    /// Returns the number of redo entries currently stacked.
    #[must_use]
    pub fn redo_depth(&self) -> usize {
        self.redo_stack.len()
    }

    /// Validates and commits `tx` atomically, bumping [`BufferVersion`], shifting
    /// extmarks, and recording undo history (with Insert-mode [`UndoGroupId`] coalescing).
    ///
    /// Empty / no-op transactions succeed without bumping [`BufferVersion`] or pushing
    /// onto the undo stack.
    pub fn commit(&mut self, tx: Transaction) -> Result<Vec<InputEdit>, TxError> {
        tx.changes.validate_against(&self.rope)?;
        if tx.changes.is_empty() {
            return Ok(Vec::new());
        }

        let pre_image = self.rope.clone();
        let inverse = tx.invert(&pre_image)?;
        let input_edits = tx.compute_input_edits(&pre_image);

        apply_changeset_unchecked(&mut self.rope, &tx.changes);
        let extmarks_before = self.extmarks.apply_changes(&tx.changes);
        self.version = self.version.next();

        // Any redo history whose state_id matches saved_state_id is no longer reachable.
        if let Some(saved) = self.saved_state_id
            && self
                .redo_stack
                .iter()
                .any(|e| e.state_before == saved || e.state_after == saved)
            && saved != self.current_state_id
        {
            self.saved_state_id = None;
        }
        self.redo_stack.clear();

        let state_before = self.current_state_id;
        let state_after = self.next_state_id;
        self.next_state_id = self.next_state_id.saturating_add(1);
        self.current_state_id = state_after;

        let can_coalesce = tx.origin == TxOrigin::InsertGroup
            && tx.group_id.is_some()
            && self.undo_stack.last().is_some_and(|top| {
                top.origin == TxOrigin::InsertGroup && top.group_id == tx.group_id
            });

        if can_coalesce && let Some(top) = self.undo_stack.last_mut() {
            top.inverses.push(inverse);
            top.cursor_after = tx.cursor_after;
            top.state_after = state_after;
        } else {
            self.undo_stack.push(UndoEntry {
                inverses: vec![inverse],
                extmarks_before,
                group_id: tx.group_id,
                origin: tx.origin,
                cursor_before: tx.cursor_before,
                cursor_after: tx.cursor_after,
                state_before,
                state_after,
            });
        }

        Ok(input_edits)
    }

    /// Undoes the most recent undo entry atomically (including coalesced Insert-mode groups)
    /// and restores exact extmark positions.
    pub fn undo(&mut self) -> Result<Option<UndoOutcome>, TxError> {
        let Some(entry) = self.undo_stack.pop() else {
            return Ok(None);
        };

        let extmarks_before_undo = self.extmarks.capture_snapshot();
        let mut all_edits = Vec::new();
        let mut redo_inverses = Vec::with_capacity(entry.inverses.len());

        for inv in entry.inverses.iter().rev() {
            let pre_undo = self.rope.clone();
            let redo_step = inv.invert(&pre_undo)?;
            let mut edits = inv.apply(&mut self.rope)?;
            all_edits.append(&mut edits);
            redo_inverses.push(redo_step);
        }

        self.extmarks.restore(&entry.extmarks_before);
        self.version = self.version.next();
        self.current_state_id = entry.state_before;

        self.redo_stack.push(UndoEntry {
            inverses: redo_inverses,
            extmarks_before: extmarks_before_undo,
            group_id: entry.group_id,
            origin: entry.origin,
            cursor_before: entry.cursor_after,
            cursor_after: entry.cursor_before,
            state_before: entry.state_after,
            state_after: entry.state_before,
        });

        Ok(Some(UndoOutcome {
            input_edits: all_edits,
            cursor: entry.cursor_before,
        }))
    }

    /// Redoes the most recently undone undo entry atomically and restores exact extmark positions.
    pub fn redo(&mut self) -> Result<Option<UndoOutcome>, TxError> {
        let Some(entry) = self.redo_stack.pop() else {
            return Ok(None);
        };

        let extmarks_before_redo = self.extmarks.capture_snapshot();
        let mut all_edits = Vec::new();
        let mut undo_inverses = Vec::with_capacity(entry.inverses.len());

        for redo_step in entry.inverses.iter().rev() {
            let pre_redo = self.rope.clone();
            let undo_step = redo_step.invert(&pre_redo)?;
            let mut edits = redo_step.apply(&mut self.rope)?;
            all_edits.append(&mut edits);
            undo_inverses.push(undo_step);
        }

        self.extmarks.restore(&entry.extmarks_before);
        self.version = self.version.next();
        self.current_state_id = entry.state_before;

        self.undo_stack.push(UndoEntry {
            inverses: undo_inverses,
            extmarks_before: extmarks_before_redo,
            group_id: entry.group_id,
            origin: entry.origin,
            cursor_before: entry.cursor_after,
            cursor_after: entry.cursor_before,
            state_before: entry.state_after,
            state_after: entry.state_before,
        });

        Ok(Some(UndoOutcome {
            input_edits: all_edits,
            cursor: entry.cursor_before,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extmarks::{Gravity, NamespaceId};
    use crate::tx::{ChangeSet, Edit};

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

        // Single redo restores entire coalesced group, cursor, extmarks, and dirty state
        let redone = buf.redo().unwrap().unwrap();
        assert_eq!(redone.cursor, Some(CharIdx(7)));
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
        assert!(edits.is_empty());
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
}
