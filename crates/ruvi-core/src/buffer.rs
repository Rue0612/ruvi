//! Text buffer wrapping `ropey::Rope` with versioning, undo/redo coalescing, and safety flags.

use std::collections::{BTreeMap, VecDeque, vec_deque};
use std::path::{Path, PathBuf};

use ropey::{Rope, RopeSlice};

use crate::breakpoints::Breakpoints;
use crate::coords::{
    BufferPoint, BufferRow, ByteIdx, CharIdx, Utf16Col, byte_to_utf16_col, utf16_col_to_byte,
};
use crate::disk_stamp::DiskStamp;
use crate::display_map::InlaySpan;
use crate::extmarks::{ExtmarkSnapshot, ExtmarkStore};
use crate::file_lines::{line_count, text_end};
use crate::inlay::Inlays;
use crate::io::{IoError, identity_from_metadata};
use crate::layout::ChangeList;
use crate::moved_lines::follow_lines;
use crate::sandbox::{Led, metadata_without_links, real_path, real_path_and_link};
use crate::server_colors::ServerColors;
use crate::tx::{
    BufferVersion, ChangeSet, Edit, InputEdit, Transaction, TxError, TxOrigin, UndoGroupId,
    apply_changeset_unchecked,
};
use crate::undo_block::UndoBlock;
use crate::undo_cursor::cursor_after;

mod held;
mod reload;
mod text_states;
mod undo_tree;

pub use text_states::StateDistance;
use text_states::StateLog;
pub use undo_tree::UndoStep;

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
    /// End the last line with a line break on save (`false` here; `fixendofline`
    /// in config.toml sets it for each new buffer).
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
    /// Its place among the changes, as they were made: 1 is the first.
    number: u64,
    /// When it was made, in seconds. `None` when it comes from an undo file.
    made: Option<u64>,
}

/// `real` in the form the user and the watcher have it.
fn shown_path(real: &Path) -> PathBuf {
    #[cfg(windows)]
    let real = &crate::path_util::strip_windows_verbatim(real);
    real.to_path_buf()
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
    /// The file `path` led to when it was set or last read or written.
    real_path: Option<PathBuf>,
    /// Whether the last name of `path` was a link when it was bound.
    named_by_link: bool,
    line_ending: LineEnding,
    encoding_lossy: bool,
    has_bom: bool,
    readonly: bool,
    truncated: bool,
    large_file_guard: bool,
    binary_guard: bool,
    file_identity: Option<FileIdentity>,
    disk_stamp: DiskStamp,
    reloads: u64,
    filetype: Option<String>,
    options: BufferOptions,
    undo_stack: Vec<UndoEntry>,
    redo_stack: Vec<UndoEntry>,
    /// Undone changes that others took the place of.
    branches: Vec<undo_tree::Branch>,
    /// The number of the newest change, undone or not.
    newest_change: u64,
    current_state_id: u64,
    saved_state_id: Option<u64>,
    next_state_id: u64,
    next_undo_group: u64,
    syntax_journal: SyntaxJournal,
    change_history: ChangeHistory,
    breakpoints: Breakpoints,
    inlays: Inlays,
    /// What the language server says the names are.
    server_colors: ServerColors,
    undo_block: Option<UndoBlock>,
    states: StateLog,
    /// See [`Buffer::is_held`].
    held: bool,
    pub(crate) look: Option<Box<crate::view_look::LookOfVersion>>,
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
            real_path: None,
            named_by_link: false,
            line_ending: LineEnding::Lf,
            encoding_lossy: false,
            has_bom: false,
            readonly: false,
            truncated: false,
            large_file_guard: false,
            binary_guard: false,
            file_identity: None,
            disk_stamp: DiskStamp::Unknown,
            reloads: 0,
            filetype: None,
            options: BufferOptions::default(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            branches: Vec::new(),
            newest_change: 0,
            current_state_id: 0,
            saved_state_id: Some(0),
            next_state_id: 1,
            next_undo_group: 1,
            syntax_journal: SyntaxJournal::default(),
            change_history: ChangeHistory::default(),
            breakpoints: Breakpoints::default(),
            inlays: Inlays::default(),
            server_colors: ServerColors::default(),
            undo_block: None,
            states: StateLog::default(),
            held: false,
            look: None,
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
            self.inlays.apply(&changes);
            self.server_colors.apply(&changes);
            self.breakpoints.follow(&changes, &pre_image);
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

    /// Where the debugger stops in this file.
    #[must_use]
    pub const fn breakpoints(&self) -> &Breakpoints {
        &self.breakpoints
    }

    /// The breakpoints, to change them.
    pub const fn breakpoints_mut(&mut self) -> &mut Breakpoints {
        &mut self.breakpoints
    }

    /// Returns a mutable reference to the buffer's [`ExtmarkStore`].
    pub const fn extmarks_mut(&mut self) -> &mut ExtmarkStore {
        &mut self.extmarks
    }

    /// Sets a local (`'a'..='z'`) or special (`'`, `` ` ``, `.`, `[`, `]`, `<`, `>`, `^`) mark.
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

    pub(crate) const fn undo_block_mut(&mut self) -> &mut Option<UndoBlock> {
        &mut self.undo_block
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

    /// Sets the bound file path. It is kept whole, so that it names the same
    /// file after `:cd`.
    pub fn set_path(&mut self, path: Option<PathBuf>) {
        let led = path.as_deref().map(real_path_and_link);
        self.path = path.map(|path| std::path::absolute(&path).unwrap_or(path));
        self.real_path = None;
        self.named_by_link = false;
        if let Some((real, link)) = led {
            self.set_real_path(&real);
            self.named_by_link = link;
        }
    }

    /// Says that the buffer was read from or written to `real`, a path
    /// without links, and not to what the bound path leads to by now.
    pub(crate) fn set_real_path(&mut self, real: &Path) {
        self.real_path = Some(shown_path(real));
    }

    /// The file the buffer was read from or written to, without links.
    #[must_use]
    pub fn real_path(&self) -> Option<&Path> {
        self.real_path.as_deref()
    }

    /// [`Self::real_path`], and whether the bound path was a link that led to
    /// nothing. This is what Ruvi saw when it opened the file: the path isn't
    /// followed again, because a plugin can ask as often as it likes and
    /// choose what its links go through (decision 0070).
    #[must_use]
    pub fn led(&self) -> Option<Led> {
        Some(Led {
            real: self.real_path.clone()?,
            nowhere: self.named_by_link && self.disk_stamp == DiskStamp::Absent,
        })
    }

    /// Whether the buffer was read from or written to `real`, a path without
    /// links.
    #[must_use]
    pub fn holds_file(&self, real: &Path) -> bool {
        self.real_path.as_ref() == Some(&shown_path(real))
    }

    /// [`Self::holds_file`], also under another name of the same file, as the
    /// system tells it.
    #[must_use]
    pub fn is_same_file(&self, real: &Path) -> bool {
        let identity = || {
            let meta = metadata_without_links(real).ok()?;
            identity_from_metadata(&meta)
        };
        self.holds_file(real) || (self.file_identity.is_some() && self.file_identity == identity())
    }

    /// [`Self::real_path`], when the bound path still leads there.
    ///
    /// # Errors
    /// [`IoError::Moved`] when a link leads it to another file, which the
    /// user did not open.
    pub fn same_real_path(&self) -> Result<Option<&Path>, IoError> {
        let (Some(path), Some(real)) = (&self.path, &self.real_path) else {
            return Ok(None);
        };
        let now = shown_path(&real_path(path));
        if now == *real {
            Ok(Some(real))
        } else {
            Err(IoError::Moved(path.clone(), now))
        }
    }

    /// Whether the file still holds what was last read or written there. Then
    /// nobody else changed it, such as right after a save.
    #[must_use]
    pub fn is_file_unchanged(&self) -> bool {
        self.same_real_path()
            .is_ok_and(|real| real.is_some_and(|real| self.disk_stamp.is_at(real)))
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

    /// Returns `true` if the buffer was truncated on load because input exceeded the normal size limit.
    #[must_use]
    pub const fn truncated(&self) -> bool {
        self.truncated
    }

    /// Sets the `truncated` flag.
    pub const fn set_truncated(&mut self, truncated: bool) {
        self.truncated = truncated;
    }

    /// Returns a plain-language warning when any load-time safety guard is active on this buffer.
    #[must_use]
    pub fn guard_warning(&self) -> Option<String> {
        let mut reasons = Vec::new();
        if self.truncated {
            reasons.push("truncated at 10 MiB; write a copy with :w <path>");
        } else if self.large_file_guard {
            reasons.push("long line (>10 KiB)");
        }
        if self.binary_guard {
            reasons.push("binary file (NUL bytes)");
        }
        if self.encoding_lossy {
            reasons.push("lossy UTF-8 decoding");
        }
        if reasons.is_empty() {
            return None;
        }
        Some(format!(
            "Warning: opened read-only ({})",
            reasons.join("; ")
        ))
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
    pub fn set_filetype(&mut self, filetype: Option<String>) {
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

    /// What the file held when it was last read or written.
    #[must_use]
    pub const fn disk_stamp(&self) -> DiskStamp {
        self.disk_stamp
    }

    /// Records what the file holds, after reading or writing it, or once the
    /// user agreed to replace it.
    pub const fn set_disk_stamp(&mut self, stamp: DiskStamp) {
        self.disk_stamp = stamp;
    }

    /// Returns a shared reference to the buffer's local marks (`'a'..='z'`).
    #[must_use]
    pub const fn local_marks(&self) -> &BTreeMap<char, ByteIdx> {
        &self.local_marks
    }

    /// The inlay hints at the current text.
    #[must_use]
    pub const fn inlays(&self) -> &Inlays {
        &self.inlays
    }

    /// Replaces the inlay hints, given for the current text. Returns whether
    /// they differ.
    pub(crate) fn set_inlays(&mut self, spans: Vec<InlaySpan>) -> bool {
        self.inlays.replace(spans)
    }

    /// What the language server says the names are, at the current text.
    #[must_use]
    pub const fn server_colors(&self) -> &ServerColors {
        &self.server_colors
    }

    pub(crate) const fn server_colors_mut(&mut self) -> &mut ServerColors {
        &mut self.server_colors
    }

    /// Drops the undo and redo history; the text stays.
    pub fn forget_undo(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.branches.clear();
        self.newest_change = 0;
        self.states.forget_changes();
    }

    /// Exports the changes that `u` and `<C-r>` reach, for persistence (`undofile`).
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
        // The file saved may be one of the texts that this leaves out.
        let kept = |saved: &u64| {
            let mut entries = self.undo_stack.iter().chain(&self.redo_stack);
            *saved == self.current_state_id
                || entries.any(|e| [e.state_before, e.state_after].contains(saved))
        };
        let saved_state_id = self.saved_state_id.filter(kept);
        UndoHistorySnapshot {
            undo_stack: self.undo_stack.iter().map(map_entry).collect(),
            redo_stack: self.redo_stack.iter().map(map_entry).collect(),
            current_state_id: self.current_state_id,
            saved_state_id,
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

        let map_entry = |(number, e): (u64, UndoEntrySnapshot)| -> UndoEntry {
            UndoEntry {
                number,
                inverses: e.inverses,
                extmarks_before: e.extmarks_before,
                marks_before: e.marks_before,
                group_id: e.group_id,
                origin: e.origin,
                cursor_before: e.cursor_before,
                cursor_after: e.cursor_after,
                state_before: e.state_before,
                state_after: e.state_after,
                made: None,
            }
        };

        for e in history.undo_stack.iter().chain(history.redo_stack.iter()) {
            max_state = max_state.max(e.state_before).max(e.state_after);
            if let Some(gid) = e.group_id {
                max_group = max_group.max(gid.0);
            }
        }

        self.forget_undo();
        self.undo_stack = (1..).zip(history.undo_stack).map(map_entry).collect();
        self.newest_change = (self.undo_stack.len() + history.redo_stack.len()) as u64;
        // The first one to redo is the last of the stack.
        let numbers = (1..=self.newest_change).rev();
        let undone = numbers.zip(history.redo_stack);
        self.redo_stack = undone.map(map_entry).collect();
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
        self.held = false;
        self.states.save(self.change_number());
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

    /// How many lines the file has: see [`crate::file_lines`].
    #[must_use]
    pub fn len_lines(&self) -> usize {
        line_count(&self.rope)
    }

    /// The end of the last line: see [`crate::file_lines::text_end`].
    #[must_use]
    pub fn text_end(&self) -> CharIdx {
        text_end(&self.rope)
    }

    /// Returns a slice for `row`, or `None` if `row` is out of bounds.
    #[must_use]
    pub fn line(&self, row: BufferRow) -> Option<RopeSlice<'_>> {
        if row.0 < self.len_lines() {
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

        self.note_origin(tx.origin);
        let pre_image = self.rope.clone();
        let inverse = tx.invert(&pre_image)?;
        let input_edits = tx.compute_input_edits(&pre_image);
        let marks_before = self.local_marks.clone();

        apply_changeset_unchecked(&mut self.rope, &tx.changes);
        self.syntax_journal.record(&input_edits);
        let extmarks_before = self.extmarks.apply_changes(&tx.changes);
        shift_marks(&mut self.local_marks, &tx.changes);
        self.follow_change(&tx.changes, &input_edits);
        self.version = self.version.next();

        let state_before = self.current_state_id;
        let state_after = self.next_state_id;
        self.next_state_id = self.next_state_id.saturating_add(1);
        self.current_state_id = state_after;

        // Where something was undone, a new change is a step of its own.
        let can_coalesce = self.redo_stack.is_empty()
            && self.undo_stack.last().is_some_and(|top| {
                let same_insert = tx.origin == TxOrigin::InsertGroup
                    && tx.group_id.is_some()
                    && top.origin == TxOrigin::InsertGroup
                    && top.group_id == tx.group_id;
                same_insert || UndoBlock::joins(self.undo_block.as_ref(), top.state_after)
            });
        if let Some(block) = self.undo_block.as_mut() {
            block.note(state_after, &input_edits);
        }

        if matches!(tx.origin, TxOrigin::User | TxOrigin::InsertGroup)
            && let (Some(first_edit), Some(last_edit)) = (input_edits.first(), input_edits.last())
        {
            let change_start = ByteIdx(self.snap_char_boundary_down(first_edit.start_byte));
            let last_start = self.snap_char_boundary_down(last_edit.start_byte);
            let change_end_raw = last_edit.new_end_byte.min(self.rope.len_bytes());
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

        let made = self.states.change();
        if can_coalesce && let Some(top) = self.undo_stack.last_mut() {
            top.inverses.push(inverse);
            top.cursor_after = tx.cursor_after.or(top.cursor_after);
            top.state_after = state_after;
        } else {
            self.set_undone_aside();
            self.newest_change += 1;
            self.undo_stack.push(UndoEntry {
                number: self.newest_change,
                inverses: vec![inverse],
                extmarks_before,
                marks_before,
                group_id: tx.group_id,
                origin: tx.origin,
                cursor_before: tx.cursor_before,
                cursor_after: tx.cursor_after,
                state_before,
                state_after,
                made: Some(made),
            });
        }

        self.inlays.apply(&tx.changes);
        self.server_colors.apply(&tx.changes);
        self.breakpoints.follow(&tx.changes, &pre_image);
        self.change_history.record(BufferChange {
            version: self.version,
            pre_image,
            changes: tx.changes,
        });
        Ok(input_edits)
    }

    /// The change the text ends with now, as [`Self::holds_change`] takes it.
    #[must_use]
    pub const fn last_change(&self) -> u64 {
        self.current_state_id
    }

    /// Whether `change` is in the text (`Some(true)`) or undone and still
    /// there to redo (`Some(false)`). `None` when the history no longer has it.
    #[must_use]
    pub fn holds_change(&self, change: u64) -> Option<bool> {
        if self.undo_stack.iter().any(|e| e.state_after == change) {
            return Some(true);
        }
        self.is_undone(change).then_some(false)
    }

    /// Undoes the most recent undo entry atomically (including coalesced Insert-mode groups)
    /// and restores exact extmark and local mark positions.
    pub fn undo(&mut self) -> Result<Option<UndoOutcome>, TxError> {
        let Some(entry) = self.undo_stack.pop() else {
            return Ok(None);
        };

        self.note_origin(entry.origin);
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
            self.extmarks.apply_changes(&inv.changes);
            self.follow_change(&inv.changes, &edits);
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
            made: entry.made,
            number: entry.number,
        });
        self.states.step(entry.number, entry.made, true);

        self.syntax_journal.record(&all_edits);
        if let Some(block) = self.undo_block.as_mut() {
            block.journal(&all_edits);
        }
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

        self.note_origin(entry.origin);
        let extmarks_before_redo = self.extmarks.capture_snapshot();
        let marks_before_redo = self.local_marks.clone();
        let before = self.rope.clone();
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
            self.extmarks.apply_changes(&redo_step.changes);
            self.follow_change(&redo_step.changes, &edits);
            all_edits.append(&mut edits);
            undo_inverses.push(undo_step);
        }

        self.extmarks.restore(&entry.extmarks_before);
        self.restore_local_marks(&entry.marks_before);
        self.version = self.version.next();
        let cursor = entry
            .cursor_after
            .map(|found| cursor_after(found, &before, &steps, &self.rope));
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
            made: entry.made,
            number: entry.number,
        });
        self.states.step(entry.number, entry.made, false);

        self.syntax_journal.record(&all_edits);
        if let Some(block) = self.undo_block.as_mut() {
            block.journal(&all_edits);
        }
        Ok(Some(UndoOutcome {
            input_edits: all_edits,
            cursor,
        }))
    }

    /// Moves what an undo doesn't restore along with a change: the marks that
    /// Ruvi sets itself, and the places of `g;`.
    fn follow_change(&mut self, changes: &ChangeSet, edits: &[InputEdit]) {
        shift_marks(&mut self.special_marks, changes);
        follow_lines(self.changelist.rows_mut(), edits);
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

/// Moves `marks` along with `changes`.
fn shift_marks(marks: &mut BTreeMap<char, ByteIdx>, changes: &ChangeSet) {
    for edit in changes.edits().iter().rev().filter(|e| !e.is_no_op()) {
        for pos in marks.values_mut() {
            pos.0 = shift_byte_left(pos.0, edit);
        }
    }
}

const fn is_valid_buffer_mark(name: char) -> bool {
    name.is_ascii_lowercase() || matches!(name, '\'' | '`' | '.' | '[' | ']' | '<' | '>' | '^')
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
#[path = "buffer_tests.rs"]
mod tests;
