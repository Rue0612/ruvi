//! Committing a plugin's change to a buffer (`editor/edit`, streams,
//! reviews) while the cursor stays on the text it was on.

use ruvi_core::coords::{ByteIdx, CharIdx};
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::tx::{ChangeSet, Gravity, InputEdit, Transaction, TxError, TxOrigin, UndoGroupId};
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};

/// Commits `changes` to buffer `id` and keeps the cursor on the text it was
/// on. Returns the buffer's version afterwards. Nothing happens for an
/// empty change.
///
/// # Errors
/// `REQUEST_FAILED` when the buffer refuses the change.
pub(crate) fn commit(
    editor: &mut EditorState,
    id: BufferId,
    changes: ChangeSet,
    origin: TxOrigin,
    group: Option<UndoGroupId>,
) -> Result<u64, ResponseError> {
    commit_with(
        editor,
        id,
        changes,
        (origin, group),
        EditorState::commit_buffer,
    )
}

/// How a change reaches the buffer: [`EditorState::commit_buffer`], or
/// [`EditorState::commit_scratch`] for a stream the host already allowed.
pub(crate) type CommitFn =
    fn(&mut EditorState, BufferId, Transaction) -> Result<Vec<InputEdit>, TxError>;

/// [`commit`] through `apply`.
pub(crate) fn commit_with(
    editor: &mut EditorState,
    id: BufferId,
    changes: ChangeSet,
    (origin, group): (TxOrigin, Option<UndoGroupId>),
    apply: CommitFn,
) -> Result<u64, ResponseError> {
    let version = |editor: &EditorState| editor.buffer(id).map_or(0, |b| b.version().0);
    if changes.is_empty() {
        return Ok(version(editor));
    }
    let active = editor.active_buffer_id() == id;
    let cursor = editor.cursor();
    let moved = active.then(|| {
        let rope = editor.active_buffer().rope();
        let byte = rope.char_to_byte(cursor.0.min(rope.len_chars()));
        changes.map_offset(ByteIdx(byte), Gravity::Left).0
    });
    let tx = Transaction::new(changes, active.then_some(cursor), None, group, origin);
    apply(editor, id, tx).map_err(|err| {
        ResponseError::new(
            error_codes::REQUEST_FAILED,
            format!("the edit was refused: {err}"),
        )
    })?;
    // Its plugin may be allowed to change buffers, but not files.
    if let Some(buffer) = editor.buffer_mut(id) {
        buffer.hold();
    }
    if let Some(byte) = moved {
        let rope = editor.active_buffer().rope();
        let byte = byte.min(rope.len_bytes());
        editor.set_cursor(CharIdx(rope.byte_to_char(byte)));
    }
    Ok(version(editor))
}
