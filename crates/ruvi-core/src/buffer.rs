//! Text buffer wrapping `ropey::Rope` with versioning, undo/redo coalescing, and safety flags.

use std::collections::{BTreeMap, VecDeque, vec_deque};
use std::path::PathBuf;

use compact_str::CompactString;
use ropey::{Rope, RopeSlice};

use crate::coords::{
    BufferPoint, BufferRow, ByteIdx, CharIdx, Utf16Col, byte_to_utf16_col, utf16_col_to_byte,
};
use crate::extmarks::{ExtmarkSnapshot, ExtmarkStore};
use crate::layout::ChangeList;
use crate::tx::{
    BufferVersion, ChangeSet, Edit, InputEdit, Transaction, TxError, TxOrigin, UndoGroupId,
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

/// Position of a buffer-local or special mark in `(row, byte_col)` coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct BufferMark {
    /// 0-based buffer row.
    pub row: BufferRow,
    /// 0-based UTF-8 byte column within `row`.
    pub byte_col: usize,
}

/// Result returned from [`Buffer::undo`] or [`Buffer::redo`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UndoOutcome {
    /// Sequential [`InputEdit`] deltas emitted by the undo/redo operations.
    pub input_edits: Vec<InputEdit>,
    /// Target cursor position to restore after the undo/redo, if recorded.
    pub cursor: Option<CharIdx>,
}

/// Public serializable/transferable snapshot of a single undo/redo stack entry.
#[derive(Clone, Debug)]
pub struct UndoEntrySnapshot {
    /// Inverse transactions in chronological commit order.
    pub inverses: Vec<Transaction>,
    /// Extmark positions before the first step of this entry.
    pub extmarks_before: ExtmarkSnapshot,
    /// Local mark (`'a'..='z'`) byte positions before the first step of this entry.
    pub marks_before: BTreeMap<char, ByteIdx>,
    /// Group ID if created by Insert-mode typing.
    pub group_id: Option<UndoGroupId>,
    /// Origin of the entry.
    pub origin: TxOrigin,
    /// Cursor position prior to the first step of this entry.
    pub cursor_before: Option<CharIdx>,
    /// Cursor position after the last step of this entry.
    pub cursor_after: Option<CharIdx>,
    /// Clean/dirty state ID before this entry.
    pub state_before: u64,
    /// Clean/dirty state ID after this entry.
    pub state_after: u64,
}

/// Complete undo/redo history state exported from or restored into a [`Buffer`].
#[derive(Clone, Debug, Default)]
pub struct UndoHistorySnapshot {
    /// Stack of undo entries (oldest to newest).
    pub undo_stack: Vec<UndoEntrySnapshot>,
    /// Stack of redo entries (oldest to newest).
    pub redo_stack: Vec<UndoEntrySnapshot>,
    /// Current state ID.
    pub current_state_id: u64,
    /// Saved/clean state ID, if reachable.
    pub saved_state_id: Option<u64>,
    /// Next state ID allocator value.
    pub next_state_id: u64,
    /// Next Insert-mode undo group ID allocator value.
    pub next_undo_group: u64,
}

/// Buffer-local editing and formatting options (populated by `.editorconfig` and `:set`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BufferOptions {
    /// Expand inserted tabs into spaces (`true`).
    pub expandtab: bool,
    /// Number of columns for auto-indent / shift operators (`4`, `0` = follow `tabstop`).
    pub shiftwidth: u8,
    /// Optional buffer-local tabstop override.
    pub tab_width: Option<u8>,
    /// Strip trailing whitespace before saving (`false`).
    pub trim_trailing_whitespace: bool,
    /// Ensure a final newline on save (`false`).
    pub insert_final_newline: bool,
}

impl Default for BufferOptions {
    fn default() -> Self {
        Self {
            expandtab: true,
            shiftwidth: 4,
            tab_width: None,
            trim_trailing_whitespace: false,
            insert_final_newline: false,
        }
    }
}

/// Single entry on the undo or redo stack (potentially coalescing multiple Insert-mode commits).
#[derive(Clone, Debug)]
struct UndoEntry {
    /// Inverse transactions in chronological commit order (iterated in reverse on undo/redo).
    inverses: Vec<Transaction>,
    /// Extmark positions before the first step of this entry.
    extmarks_before: ExtmarkSnapshot,
    /// Local mark (`'a'..='z'`) byte positions before the first step of this entry.
    marks_before: BTreeMap<char, ByteIdx>,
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
    local_marks: BTreeMap<char, ByteIdx>,
    special_marks: BTreeMap<char, ByteIdx>,
    changelist: ChangeList,
    path: Option<PathBuf>,
    line_ending: LineEnding,
    encoding_lossy: bool,
    has_bom: bool,
    readonly: bool,
    large_file_guard: bool,
    binary_guard: bool,
    file_identity: Option<FileIdentity>,
    filetype: Option<CompactString>,
    options: BufferOptions,
    undo_stack: Vec<UndoEntry>,
    redo_stack: Vec<UndoEntry>,
    current_state_id: u64,
    saved_state_id: Option<u64>,
    next_state_id: u64,
    next_undo_group: u64,
    syntax_journal: SyntaxJournal,
    change_history: ChangeHistory,
}

/// Number of [`BufferChange`]s a [`Buffer`] keeps for [`Buffer::changes_since`].
pub const CHANGE_HISTORY_CAP: usize = 64;

/// One recorded text change, for consumers that follow a buffer
/// incrementally (language servers, rebasing diagnostics).
#[derive(Clone, Debug)]
pub struct BufferChange {
    /// Buffer version once this change is applied.
    ///
    /// Undoing or redoing a coalesced Insert-mode group records one change
    /// per step, all with the same version.
    pub version: BufferVersion,
    /// Text the edits apply to. Cloning a [`Rope`] is `O(1)`.
    pub pre_image: Rope,
    /// Edits in `pre_image` byte coordinates.
    pub changes: ChangeSet,
}

/// Bounded log of the most recent [`BufferChange`]s, oldest first.
#[derive(Clone, Debug, Default)]
struct ChangeHistory {
    entries: VecDeque<BufferChange>,
    /// Every change made after this version is still in `entries`.
    floor: BufferVersion,
}

impl ChangeHistory {
    fn record(&mut self, change: BufferChange) {
        self.entries.push_back(change);
        while self.entries.len() > CHANGE_HISTORY_CAP {
            let Some(evicted) = self.entries.pop_front() else {
                break;
            };
            // Drop the rest of that version too, so no version is half present.
            while self
                .entries
                .front()
                .is_some_and(|change| change.version == evicted.version)
            {
                self.entries.pop_front();
            }
            self.floor = evicted.version;
        }
    }

    /// Forgets every change: the text was replaced in a way edits cannot describe.
    fn reset(&mut self, version: BufferVersion) {
        self.entries.clear();
        self.floor = version;
    }

    fn since(
        &self,
        version: BufferVersion,
        current: BufferVersion,
    ) -> Option<vec_deque::Iter<'_, BufferChange>> {
        if version < self.floor || version > current {
            return None;
        }
        let first = self
            .entries
            .partition_point(|change| change.version <= version);
        Some(self.entries.range(first..))
    }
}

/// Maximum number of [`InputEdit`]s kept for a syntax tree before falling back to a full re-parse.
const SYNTAX_JOURNAL_CAP: usize = 4096;

/// Edits a syntax tree has not seen yet; see [`Buffer::take_syntax_edits`].
#[derive(Clone, Debug, Default)]
struct SyntaxJournal {
    edits: Vec<InputEdit>,
    /// The text changed in a way edits cannot describe (reload, overflow).
    reset: bool,
}

impl SyntaxJournal {
    fn record(&mut self, edits: &[InputEdit]) {
        if self.reset {
            return;
        }
        if self.edits.len() + edits.len() > SYNTAX_JOURNAL_CAP {
            self.mark_reset();
        } else {
            self.edits.extend_from_slice(edits);
        }
    }

    fn mark_reset(&mut self) {
        self.edits = Vec::new();
        self.reset = true;
    }
}

/// Pending text changes for an incremental syntax tree, from [`Buffer::take_syntax_edits`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyntaxEdits {
    /// Apply these edits in order, then re-parse incrementally.
    Incremental(Vec<InputEdit>),
    /// The text was replaced wholesale; drop the tree and parse from scratch.
    Reset,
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
            local_marks: BTreeMap::new(),
            special_marks: BTreeMap::new(),
            changelist: ChangeList::new(),
            path: None,
            line_ending: LineEnding::Lf,
            encoding_lossy: false,
            has_bom: false,
            readonly: false,
            large_file_guard: false,
            binary_guard: false,
            file_identity: None,
            filetype: None,
            options: BufferOptions::default(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            current_state_id: 0,
            saved_state_id: Some(0),
            next_state_id: 1,
            next_undo_group: 1,
            syntax_journal: SyntaxJournal::default(),
            change_history: ChangeHistory::default(),
        }
    }

    /// Returns the changes made after `version`, oldest first.
    ///
    /// Applying each [`BufferChange::changes`] to its `pre_image` in order
    /// turns the text of `version` into the current text. Returns `None` when
    /// that history is incomplete: `version` is more than
    /// [`CHANGE_HISTORY_CAP`] changes old, predates a reload from disk, or is
    /// newer than [`Self::version`]. Consumers then resynchronize from the
    /// full text.
    #[must_use]
    pub fn changes_since(
        &self,
        version: BufferVersion,
    ) -> Option<vec_deque::Iter<'_, BufferChange>> {
        self.change_history.since(version, self.version)
    }

    /// Records undo/redo steps, each with the text it applied to, under the current version.
    fn record_steps(&mut self, steps: Vec<(Rope, ChangeSet)>) {
        for (pre_image, changes) in steps {
            self.change_history.record(BufferChange {
                version: self.version,
                pre_image,
                changes,
            });
        }
    }

    /// Drains the edits made since the last call, for keeping a syntax tree in sync.
    ///
    /// Every commit, undo and redo is recorded; a reload from disk (or more
    /// than a few thousand pending edits) yields [`SyntaxEdits::Reset`].
    pub fn take_syntax_edits(&mut self) -> SyntaxEdits {
        let journal = std::mem::take(&mut self.syntax_journal);
        if journal.reset {
            SyntaxEdits::Reset
        } else {
            SyntaxEdits::Incremental(journal.edits)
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

    /// Sets a local (`'a'..='z'`) or special (`'`, `` ` ``, `.`, `[`, `]`, `<`, `>`) mark.
    ///
    /// Returns `false` if `name` is not a valid buffer mark name.
    pub fn set_mark(&mut self, name: char, point: BufferPoint) -> bool {
        if !is_valid_buffer_mark(name) {
            return false;
        }
        let byte = self.buffer_point_to_byte(point);
        if name.is_ascii_lowercase() {
            self.local_marks.insert(name, byte);
        } else {
            self.special_marks.insert(name, byte);
        }
        true
    }

    /// Returns the resolved [`BufferPoint`] of a local or special mark, if set.
    #[must_use]
    pub fn mark(&self, name: char) -> Option<BufferPoint> {
        let byte = if name.is_ascii_lowercase() {
            self.local_marks.get(&name).copied()?
        } else {
            self.special_marks.get(&name).copied()?
        };
        Some(self.byte_to_buffer_point(byte))
    }

    /// Local marks (`'a'..='z'`) and where they are, in name order.
    pub fn local_mark_points(&self) -> impl Iterator<Item = (char, BufferPoint)> + '_ {
        self.local_marks
            .iter()
            .map(|(&name, &byte)| (name, self.byte_to_buffer_point(byte)))
    }

    /// Converts a [`BufferPoint`] into a clamped [`CharIdx`].
    #[must_use]
    pub fn point_to_char(&self, point: BufferPoint) -> CharIdx {
        let byte = self.buffer_point_to_byte(point);
        CharIdx(self.rope.byte_to_char(byte.0.min(self.rope.len_bytes())))
    }

    /// Returns a shared reference to the buffer's [`ChangeList`].
    #[must_use]
    pub const fn changelist(&self) -> &ChangeList {
        &self.changelist
    }

    /// Returns a mutable reference to the buffer's [`ChangeList`].
    pub const fn changelist_mut(&mut self) -> &mut ChangeList {
        &mut self.changelist
    }

    fn buffer_point_to_byte(&self, point: BufferPoint) -> ByteIdx {
        let total_lines = self.rope.len_lines().max(1);
        let row = point.row.0.min(total_lines - 1);
        let line_start = self.rope.line_to_byte(row);
        let line_len = self.rope.line(row).len_bytes();
        let raw = (line_start + point.byte_col.min(line_len)).min(self.rope.len_bytes());
        ByteIdx(self.snap_char_boundary_down(raw))
    }

    fn byte_to_buffer_point(&self, byte: ByteIdx) -> BufferPoint {
        let aligned = self.snap_char_boundary_down(byte.0.min(self.rope.len_bytes()));
        let row = self.rope.byte_to_line(aligned);
        let line_start = self.rope.line_to_byte(row);
        BufferPoint::new(BufferRow(row), aligned.saturating_sub(line_start))
    }

    fn snap_char_boundary_down(&self, byte: usize) -> usize {
        let clamped = byte.min(self.rope.len_bytes());
        let ch = self.rope.byte_to_char(clamped);
        self.rope.char_to_byte(ch)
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

    /// Returns a shared reference to the buffer-local [`BufferOptions`].
    #[must_use]
    pub const fn options(&self) -> &BufferOptions {
        &self.options
    }

    /// Returns a mutable reference to the buffer-local [`BufferOptions`].
    pub const fn options_mut(&mut self) -> &mut BufferOptions {
        &mut self.options
    }

    /// Returns a shared reference to the buffer's local marks (`'a'..='z'`).
    #[must_use]
    pub const fn local_marks(&self) -> &BTreeMap<char, ByteIdx> {
        &self.local_marks
    }

    /// Replaces the buffer's disk-backed contents and guards from a freshly loaded [`Buffer`],
    /// clearing stale undo history, marks, and change list while bumping [`BufferVersion`].
    pub fn replace_from_disk(&mut self, reloaded: Buffer) {
        self.rope = reloaded.rope;
        self.syntax_journal.mark_reset();
        self.line_ending = reloaded.line_ending;
        self.has_bom = reloaded.has_bom;
        self.encoding_lossy = reloaded.encoding_lossy;
        self.large_file_guard = reloaded.large_file_guard;
        self.binary_guard = reloaded.binary_guard;
        self.readonly = reloaded.readonly;
        self.file_identity = reloaded.file_identity;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.local_marks.clear();
        self.special_marks.clear();
        self.changelist = ChangeList::new();
        self.saved_state_id = Some(self.current_state_id);
        self.version = self.version.next();
        self.change_history.reset(self.version);
    }

    /// Exports the buffer's complete undo/redo history for persistence (`undofile`).
    #[must_use]
    pub fn export_undo_history(&self) -> UndoHistorySnapshot {
        let map_entry = |e: &UndoEntry| UndoEntrySnapshot {
            inverses: e.inverses.clone(),
            extmarks_before: e.extmarks_before.clone(),
            marks_before: e.marks_before.clone(),
            group_id: e.group_id,
            origin: e.origin,
            cursor_before: e.cursor_before,
            cursor_after: e.cursor_after,
            state_before: e.state_before,
            state_after: e.state_after,
        };
        UndoHistorySnapshot {
            undo_stack: self.undo_stack.iter().map(map_entry).collect(),
            redo_stack: self.redo_stack.iter().map(map_entry).collect(),
            current_state_id: self.current_state_id,
            saved_state_id: self.saved_state_id,
            next_state_id: self.next_state_id,
            next_undo_group: self.next_undo_group,
        }
    }

    /// Validates and restores a previously exported [`UndoHistorySnapshot`] into this buffer.
    pub fn restore_undo_history(&mut self, history: UndoHistorySnapshot) -> Result<(), TxError> {
        let mut undo_rope = self.rope.clone();
        for entry in history.undo_stack.iter().rev() {
            for inv in entry.inverses.iter().rev() {
                inv.apply(&mut undo_rope)?;
            }
        }
        let mut redo_rope = self.rope.clone();
        for entry in history.redo_stack.iter().rev() {
            for inv in entry.inverses.iter().rev() {
                inv.apply(&mut redo_rope)?;
            }
        }

        let mut max_state = history
            .current_state_id
            .max(history.saved_state_id.unwrap_or(0));
        let mut max_group = 0u64;

        let map_entry = |e: UndoEntrySnapshot| -> UndoEntry {
            UndoEntry {
                inverses: e.inverses,
                extmarks_before: e.extmarks_before,
                marks_before: e.marks_before,
                group_id: e.group_id,
                origin: e.origin,
                cursor_before: e.cursor_before,
                cursor_after: e.cursor_after,
                state_before: e.state_before,
                state_after: e.state_after,
            }
        };

        for e in history.undo_stack.iter().chain(history.redo_stack.iter()) {
            max_state = max_state.max(e.state_before).max(e.state_after);
            if let Some(gid) = e.group_id {
                max_group = max_group.max(gid.0);
            }
        }

        self.undo_stack = history.undo_stack.into_iter().map(map_entry).collect();
        self.redo_stack = history.redo_stack.into_iter().map(map_entry).collect();
        self.current_state_id = history.current_state_id;
        self.saved_state_id = history.saved_state_id;
        self.next_state_id = history.next_state_id.max(max_state.saturating_add(1));
        self.next_undo_group = history
            .next_undo_group
            .max(max_group.saturating_add(1))
            .max(1);
        Ok(())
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
    #[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
    pub fn commit(&mut self, tx: Transaction) -> Result<Vec<InputEdit>, TxError> {
        tx.changes.validate_against(&self.rope)?;
        if tx.changes.is_empty() {
            return Ok(Vec::new());
        }

        let pre_image = self.rope.clone();
        let inverse = tx.invert(&pre_image)?;
        let input_edits = tx.compute_input_edits(&pre_image);
        let marks_before = self.local_marks.clone();

        apply_changeset_unchecked(&mut self.rope, &tx.changes);
        self.syntax_journal.record(&input_edits);
        let extmarks_before = self.extmarks.apply_changes(&tx.changes);
        for edit in tx.changes.edits().iter().rev() {
            if edit.is_no_op() {
                continue;
            }
            for pos in self.local_marks.values_mut() {
                pos.0 = shift_byte_left(pos.0, edit);
            }
            for (&name, pos) in &mut self.special_marks {
                if matches!(name, '\'' | '`' | '<' | '>') {
                    pos.0 = shift_byte_left(pos.0, edit);
                }
            }
        }
        // Clamp only once every edit has been applied: positions are still in
        // intermediate coordinates while the loop runs, so clamping inside it
        // would collapse marks that sit past the final buffer length mid-way.
        let max_bytes = self.rope.len_bytes();
        for pos in self.local_marks.values_mut() {
            pos.0 = pos.0.min(max_bytes);
        }
        for (&name, pos) in &mut self.special_marks {
            if matches!(name, '\'' | '`' | '<' | '>') {
                pos.0 = pos.0.min(max_bytes);
            }
        }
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

        if matches!(tx.origin, TxOrigin::User | TxOrigin::InsertGroup)
            && let (Some(first_edit), Some(last_edit)) = (input_edits.first(), input_edits.last())
        {
            let change_start = ByteIdx(self.snap_char_boundary_down(first_edit.start_byte));
            let last_start = self.snap_char_boundary_down(last_edit.start_byte);
            let change_end_raw = last_edit.new_end_byte.min(max_bytes);
            let change_end = if change_end_raw > last_start {
                ByteIdx(
                    self.snap_char_boundary_down(change_end_raw - 1)
                        .max(last_start),
                )
            } else {
                ByteIdx(last_start)
            };
            let dot_byte = if can_coalesce {
                ByteIdx(last_start)
            } else {
                change_start
            };
            let change_pt = self.byte_to_buffer_point(dot_byte);
            self.special_marks.insert('.', dot_byte);
            self.special_marks.insert(']', change_end);
            if can_coalesce {
                self.changelist.record_coalesced(change_pt);
            } else {
                self.special_marks.insert('[', change_start);
                self.changelist.record(change_pt);
            }
        }

        if can_coalesce && let Some(top) = self.undo_stack.last_mut() {
            top.inverses.push(inverse);
            top.cursor_after = tx.cursor_after;
            top.state_after = state_after;
        } else {
            self.undo_stack.push(UndoEntry {
                inverses: vec![inverse],
                extmarks_before,
                marks_before,
                group_id: tx.group_id,
                origin: tx.origin,
                cursor_before: tx.cursor_before,
                cursor_after: tx.cursor_after,
                state_before,
                state_after,
            });
        }

        self.change_history.record(BufferChange {
            version: self.version,
            pre_image,
            changes: tx.changes,
        });
        Ok(input_edits)
    }

    /// Undoes the most recent undo entry atomically (including coalesced Insert-mode groups)
    /// and restores exact extmark and local mark positions.
    pub fn undo(&mut self) -> Result<Option<UndoOutcome>, TxError> {
        let Some(entry) = self.undo_stack.pop() else {
            return Ok(None);
        };

        let extmarks_before_undo = self.extmarks.capture_snapshot();
        let marks_before_undo = self.local_marks.clone();
        let mut all_edits = Vec::new();
        let mut redo_inverses = Vec::with_capacity(entry.inverses.len());
        let mut steps = Vec::with_capacity(entry.inverses.len());

        for inv in entry.inverses.iter().rev() {
            let pre_undo = self.rope.clone();
            let redo_step = inv.invert(&pre_undo)?;
            let mut edits = inv.apply(&mut self.rope)?;
            if !edits.is_empty() {
                steps.push((pre_undo, inv.changes.clone()));
            }
            all_edits.append(&mut edits);
            redo_inverses.push(redo_step);
        }

        self.extmarks.restore(&entry.extmarks_before);
        self.restore_local_marks(&entry.marks_before);
        self.version = self.version.next();
        self.record_steps(steps);
        self.current_state_id = entry.state_before;

        self.redo_stack.push(UndoEntry {
            inverses: redo_inverses,
            extmarks_before: extmarks_before_undo,
            marks_before: marks_before_undo,
            group_id: entry.group_id,
            origin: entry.origin,
            cursor_before: entry.cursor_after,
            cursor_after: entry.cursor_before,
            state_before: entry.state_after,
            state_after: entry.state_before,
        });

        self.syntax_journal.record(&all_edits);
        Ok(Some(UndoOutcome {
            input_edits: all_edits,
            cursor: entry.cursor_before,
        }))
    }

    /// Redoes the most recently undone undo entry atomically and restores exact extmark
    /// and local mark positions.
    pub fn redo(&mut self) -> Result<Option<UndoOutcome>, TxError> {
        let Some(entry) = self.redo_stack.pop() else {
            return Ok(None);
        };

        let extmarks_before_redo = self.extmarks.capture_snapshot();
        let marks_before_redo = self.local_marks.clone();
        let mut all_edits = Vec::new();
        let mut undo_inverses = Vec::with_capacity(entry.inverses.len());
        let mut steps = Vec::with_capacity(entry.inverses.len());

        for redo_step in entry.inverses.iter().rev() {
            let pre_redo = self.rope.clone();
            let undo_step = redo_step.invert(&pre_redo)?;
            let mut edits = redo_step.apply(&mut self.rope)?;
            if !edits.is_empty() {
                steps.push((pre_redo, redo_step.changes.clone()));
            }
            all_edits.append(&mut edits);
            undo_inverses.push(undo_step);
        }

        self.extmarks.restore(&entry.extmarks_before);
        self.restore_local_marks(&entry.marks_before);
        self.version = self.version.next();
        self.record_steps(steps);
        self.current_state_id = entry.state_before;

        self.undo_stack.push(UndoEntry {
            inverses: undo_inverses,
            extmarks_before: extmarks_before_redo,
            marks_before: marks_before_redo,
            group_id: entry.group_id,
            origin: entry.origin,
            cursor_before: entry.cursor_after,
            cursor_after: entry.cursor_before,
            state_before: entry.state_after,
            state_after: entry.state_before,
        });

        self.syntax_journal.record(&all_edits);
        Ok(Some(UndoOutcome {
            input_edits: all_edits,
            cursor: entry.cursor_before,
        }))
    }

    fn restore_local_marks(&mut self, snapshot: &BTreeMap<char, ByteIdx>) {
        let max_bytes = self.rope.len_bytes();
        for pos in self.local_marks.values_mut() {
            pos.0 = pos.0.min(max_bytes);
        }
        for (&name, &pos) in snapshot {
            if self.local_marks.contains_key(&name) {
                self.local_marks.insert(name, ByteIdx(pos.0.min(max_bytes)));
            }
        }
        for pos in self.special_marks.values_mut() {
            pos.0 = pos.0.min(max_bytes);
        }
    }
}

const fn is_valid_buffer_mark(name: char) -> bool {
    name.is_ascii_lowercase() || matches!(name, '\'' | '`' | '.' | '[' | ']' | '<' | '>')
}

fn shift_byte_left(pos: usize, edit: &Edit) -> usize {
    let s = edit.start.0;
    let e = edit.old_end.0;
    let new_len = edit.replacement.len();
    let old_len = e - s;
    let delta = new_len.cast_signed() - old_len.cast_signed();

    if pos < s {
        pos
    } else if pos > e {
        (pos.cast_signed() + delta).cast_unsigned()
    } else if s == e || pos == s {
        s
    } else if pos == e {
        s + new_len
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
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
    fn changes_since_is_reset_by_a_reload_from_disk() {
        let mut buf = Buffer::from_text("one");
        let before = buf.version();
        edit(&mut buf, 3, 3, " two");
        buf.replace_from_disk(Buffer::from_text("three"));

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
}
