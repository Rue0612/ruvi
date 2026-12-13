//! What external plugins can see and change in the editor: `editor/state`,
//! `editor/text` and `editor/edit` (see `:help plugin-api`).
//!
//! Everything here is plain functions over the editor, so the permission
//! check (done by the host before the call arrives) and the JSON handling
//! (done by [`crate::external_plugins`]) stay apart from the editing rules.
//!
//! Positions are 0-based `(line, char)` pairs. Reads copy only the lines
//! asked for. An edit is checked against the buffer `version` the plugin
//! saw, resolved completely, and then committed as one transaction, so it is
//! applied whole or not at all and is undone by a single `u`.

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::{ByteIdx, CharIdx};
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::tx::{ChangeSet, Edit, Gravity, Transaction, TxOrigin, UndoGroupId};
use ruvi_modal::{ModalEngine, Mode, VisualKind};
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{
    BufferInfo, BufferRef, DEFAULT_MAX_MESSAGE_LEN, EditorEditParams, EditorEditResult,
    EditorEventParams, EditorStateResult, EditorTextParams, EditorTextResult, Position,
    STALE_VERSION, TextEdit,
};

/// Room kept free in a message for the JSON around a text result.
const ENVELOPE_RESERVE: usize = 1024;

/// Most edits one `editor/edit` call may carry.
pub const MAX_EDITS_PER_CALL: usize = 100_000;

fn invalid(message: impl Into<String>) -> ResponseError {
    ResponseError::new(error_codes::INVALID_PARAMS, message)
}

fn no_buffer(buffer: BufferRef) -> ResponseError {
    invalid(format!("no buffer {}", buffer.0))
}

/// The mode name plugins see.
fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Normal | Mode::OperatorPending => "normal",
        Mode::Insert => "insert",
        Mode::Command => "command",
        Mode::Select => "select",
        Mode::Visual(VisualKind::Char) => "visual",
        Mode::Visual(VisualKind::Line) => "visual-line",
        Mode::Visual(VisualKind::Block) => "visual-block",
    }
}

/// Line and character column of char index `at` in `buffer`.
fn position_of(editor: &EditorState, buffer: BufferId, at: CharIdx) -> Position {
    let Some(rope) = editor.buffer(buffer).map(Buffer::rope) else {
        return Position { line: 0, col: 0 };
    };
    let at = at.0.min(rope.len_chars());
    let line = rope.char_to_line(at);
    Position {
        line,
        col: at - rope.line_to_char(line),
    }
}

/// What the state events (`TextChanged`, `CursorMoved`, `ModeChanged`)
/// compare between two screen updates. Small and cheap to take: no text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Watched {
    buffer: BufferId,
    version: u64,
    cursor: Position,
    mode: &'static str,
}

impl Watched {
    /// The editor's state now.
    #[must_use]
    pub fn take(editor: &EditorState, modal: &ModalEngine) -> Self {
        let buffer = editor.active_buffer_id();
        Self {
            buffer,
            version: editor.active_buffer().version().0,
            cursor: position_of(editor, buffer, editor.cursor()),
            mode: mode_name(modal.state().mode),
        }
    }
}

/// The state events for going from `before` to `now`: at most one of each.
/// `TextChanged` is about the active buffer; switching buffers is a
/// `CursorMoved` (the cursor is now somewhere else), not a text change.
#[must_use]
pub fn state_events(before: &Watched, now: &Watched) -> Vec<EditorEventParams> {
    let mut events = Vec::new();
    let buffer = Some(BufferRef(now.buffer.0));
    if now.buffer == before.buffer && now.version != before.version {
        events.push(EditorEventParams {
            buffer,
            version: Some(now.version),
            ..EditorEventParams::named("TextChanged")
        });
    }
    if now.buffer != before.buffer || now.cursor != before.cursor {
        events.push(EditorEventParams {
            buffer,
            cursor: Some(now.cursor),
            ..EditorEventParams::named("CursorMoved")
        });
    }
    if now.mode != before.mode {
        events.push(EditorEventParams {
            mode: Some(now.mode.to_owned()),
            ..EditorEventParams::named("ModeChanged")
        });
    }
    events
}

/// `editor/state`.
#[must_use]
pub fn state(editor: &EditorState, modal: &ModalEngine) -> EditorStateResult {
    let active = editor.active_buffer_id();
    let cursor = position_of(editor, active, editor.cursor());
    let selection = modal.visual_selection_snapshot(editor).map(|sel| {
        let (a, b) = (sel.anchor, sel.cursor);
        let (start, end) = if a <= b { (a, b) } else { (b, a) };
        (
            position_of(editor, active, start),
            position_of(editor, active, end),
        )
    });
    let buffers = editor
        .buffer_ids()
        .filter_map(|id| {
            let buf = editor.buffer(id)?;
            Some(BufferInfo {
                buffer: BufferRef(id.0),
                path: buf.path().cloned(),
                filetype: buf.filetype().map(str::to_owned),
                version: buf.version().0,
                modified: buf.is_dirty(),
            })
        })
        .collect();
    EditorStateResult {
        cwd: std::env::current_dir().unwrap_or_default(),
        mode: mode_name(modal.state().mode).to_owned(),
        active: BufferRef(active.0),
        cursor,
        selection,
        buffers,
    }
}

/// `editor/text`: the whole buffer, or the inclusive line range asked for.
///
/// # Errors
/// `INVALID_PARAMS` for an unknown buffer or a bad range; `REQUEST_FAILED`
/// when the text would not fit in one message (ask for `lines` instead).
pub fn text(
    editor: &EditorState,
    params: &EditorTextParams,
) -> Result<EditorTextResult, ResponseError> {
    let buf = editor
        .buffer(BufferId(params.buffer.0))
        .ok_or_else(|| no_buffer(params.buffer))?;
    let rope = buf.rope();
    let (from, to) = match params.lines {
        None => (0, rope.len_chars()),
        Some(range) => {
            let last = rope.len_lines().saturating_sub(1);
            if range.start > range.end || range.start > last {
                return Err(invalid(format!(
                    "lines {}..{} are outside the buffer ({} lines)",
                    range.start,
                    range.end,
                    last + 1
                )));
            }
            let end = range.end.min(last);
            let to = if end == last {
                rope.len_chars()
            } else {
                rope.line_to_char(end + 1)
            };
            (rope.line_to_char(range.start), to)
        }
    };
    // A char takes at least one byte, so this is a cheap lower bound that
    // refuses most oversized reads before copying anything.
    let bytes = rope.char_to_byte(to) - rope.char_to_byte(from);
    if bytes + ENVELOPE_RESERVE > DEFAULT_MAX_MESSAGE_LEN {
        return Err(ResponseError::new(
            error_codes::REQUEST_FAILED,
            format!("{bytes} bytes do not fit in one message; ask for fewer `lines`"),
        ));
    }
    Ok(EditorTextResult {
        text: rope.slice(from..to).to_string(),
        version: buf.version().0,
    })
}

/// Byte offset of `pos` in `rope`, or why it is outside the text.
pub(crate) fn byte_at(buf: &Buffer, pos: Position) -> Result<usize, String> {
    let rope = buf.rope();
    if pos.line >= rope.len_lines() {
        return Err(format!("line {} is past the end of the buffer", pos.line));
    }
    let line = rope.line(pos.line);
    let mut len = line.len_chars();
    // The line break is not a column: the end of the line is the column
    // right before it.
    if pos.line + 1 < rope.len_lines() {
        len -= 1;
        if len > 0 && line.char(len - 1) == '\r' && line.char(len) == '\n' {
            len -= 1;
        }
    }
    if pos.col > len {
        return Err(format!(
            "column {} is past the end of line {} ({len} characters)",
            pos.col, pos.line
        ));
    }
    Ok(rope.char_to_byte(rope.line_to_char(pos.line) + pos.col))
}

/// `editor/edit`: applies every edit as one undoable change.
///
/// # Errors
/// `STALE_VERSION` when the buffer changed since `version`; `INVALID_PARAMS`
/// for an unknown buffer, a position outside the text or overlapping edits.
/// Nothing is changed on error.
pub fn edit(
    editor: &mut EditorState,
    params: &EditorEditParams,
) -> Result<EditorEditResult, ResponseError> {
    if params.edits.len() > MAX_EDITS_PER_CALL {
        return Err(invalid(format!(
            "at most {MAX_EDITS_PER_CALL} edits per call"
        )));
    }
    let id = BufferId(params.buffer.0);
    let changes = {
        let buf = editor.buffer(id).ok_or_else(|| no_buffer(params.buffer))?;
        if buf.version().0 != params.version {
            return Err(ResponseError::new(
                STALE_VERSION,
                format!(
                    "the buffer is at version {}, not {}; read it again",
                    buf.version().0,
                    params.version
                ),
            ));
        }
        let rope = buf.rope();
        let mut edits = params
            .edits
            .iter()
            .enumerate()
            .map(|(i, e)| resolve(buf, e).map_err(|why| invalid(format!("edit {i}: {why}"))))
            .collect::<Result<Vec<_>, _>>()?;
        edits.sort_by_key(|e| (e.start, e.old_end));
        ChangeSet::from_edits(edits, rope)
            .map_err(|err| invalid(format!("the edits do not fit the text: {err}")))?
    };

    let version = commit(editor, id, changes, TxOrigin::External, None)?;
    Ok(EditorEditResult { version })
}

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
    editor.commit_buffer(id, tx).map_err(|err| {
        ResponseError::new(
            error_codes::REQUEST_FAILED,
            format!("the edit was refused: {err}"),
        )
    })?;
    if let Some(byte) = moved {
        let rope = editor.active_buffer().rope();
        let byte = byte.min(rope.len_bytes());
        editor.set_cursor(CharIdx(rope.byte_to_char(byte)));
    }
    Ok(version(editor))
}

fn resolve(buf: &Buffer, edit: &TextEdit) -> Result<Edit, String> {
    let start = byte_at(buf, edit.start)?;
    let end = byte_at(buf, edit.end)?;
    if end < start {
        return Err("the end is before the start".to_owned());
    }
    Ok(Edit::new(ByteIdx(start), ByteIdx(end), edit.text.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruvi_protocols::plugin::LineRange;

    fn open(text: &str) -> (EditorState, BufferId) {
        let mut editor = EditorState::new();
        let id = editor.open_text(text, None);
        editor.switch_buffer(id);
        (editor, id)
    }

    fn at(line: usize, col: usize) -> Position {
        Position { line, col }
    }

    fn replace(start: Position, end: Position, text: &str) -> TextEdit {
        TextEdit {
            start,
            end,
            text: text.to_owned(),
        }
    }

    fn params(id: BufferId, version: u64, edits: Vec<TextEdit>) -> EditorEditParams {
        EditorEditParams {
            buffer: BufferRef(id.0),
            version,
            edits,
        }
    }

    fn content(editor: &EditorState, id: BufferId) -> String {
        editor.buffer(id).unwrap().rope().to_string()
    }

    // Why: a plugin must be able to read a slice without copying the buffer.
    #[test]
    fn text_returns_only_the_lines_asked_for() {
        let (editor, id) = open("one\ntwo\nthree\n");
        let got = text(
            &editor,
            &EditorTextParams {
                buffer: BufferRef(id.0),
                lines: Some(LineRange { start: 1, end: 1 }),
            },
        )
        .unwrap();
        assert_eq!(got.text, "two\n");
    }

    // Why: the last line has no break to include, and an end past the buffer
    // is clamped instead of failing (plugins ask for "the next 200 lines").
    #[test]
    fn text_clamps_the_end_and_rejects_a_start_past_it() {
        let (editor, id) = open("one\ntwo");
        let ask = |start, end| {
            text(
                &editor,
                &EditorTextParams {
                    buffer: BufferRef(id.0),
                    lines: Some(LineRange { start, end }),
                },
            )
        };
        assert_eq!(ask(1, 99).unwrap().text, "two");
        assert!(ask(5, 6).is_err());
        assert!(ask(1, 0).is_err());
    }

    // Why: an unknown buffer id is the plugin's bug, reported as bad params.
    #[test]
    fn text_of_an_unknown_buffer_is_invalid_params() {
        let (editor, _) = open("x");
        let err = text(
            &editor,
            &EditorTextParams {
                buffer: BufferRef(9999),
                lines: None,
            },
        )
        .unwrap_err();
        assert_eq!(err.code, error_codes::INVALID_PARAMS);
    }

    // Why: columns count characters, not bytes: `é` is one column.
    #[test]
    fn edit_columns_count_characters() {
        let (mut editor, id) = open("héllo\n");
        let v = editor.buffer(id).unwrap().version().0;
        edit(
            &mut editor,
            &params(id, v, vec![replace(at(0, 2), at(0, 3), "L")]),
        )
        .unwrap();
        assert_eq!(content(&editor, id), "héLlo\n");
    }

    // Why: all edits refer to the text the plugin read, so two edits in one
    // call must not shift each other, and the order sent does not matter.
    #[test]
    fn edits_refer_to_the_text_as_read_and_any_order() {
        let (mut editor, id) = open("a\nb\nc\n");
        let v = editor.buffer(id).unwrap().version().0;
        edit(
            &mut editor,
            &params(
                id,
                v,
                vec![
                    replace(at(2, 0), at(2, 1), "C"),
                    replace(at(0, 0), at(0, 1), "A\nA2"),
                ],
            ),
        )
        .unwrap();
        assert_eq!(content(&editor, id), "A\nA2\nb\nC\n");
    }

    // Why: one request must be one undo step (the spec promises it).
    #[test]
    fn one_request_is_one_undo_step() {
        let (mut editor, id) = open("a\nb\n");
        let v = editor.buffer(id).unwrap().version().0;
        edit(
            &mut editor,
            &params(
                id,
                v,
                vec![
                    replace(at(0, 0), at(0, 1), "x"),
                    replace(at(1, 0), at(1, 1), "y"),
                ],
            ),
        )
        .unwrap();
        assert_eq!(content(&editor, id), "x\ny\n");
        editor.undo_active().unwrap();
        assert_eq!(content(&editor, id), "a\nb\n");
    }

    // Why: the plugin worked on an old version; applying would corrupt text
    // the user typed since. Nothing may change.
    #[test]
    fn a_stale_version_changes_nothing() {
        let (mut editor, id) = open("abc\n");
        let v = editor.buffer(id).unwrap().version().0;
        edit(
            &mut editor,
            &params(id, v, vec![replace(at(0, 0), at(0, 0), "x")]),
        )
        .unwrap();
        let err = edit(
            &mut editor,
            &params(id, v, vec![replace(at(0, 0), at(0, 0), "y")]),
        )
        .unwrap_err();
        assert_eq!(err.code, STALE_VERSION);
        assert_eq!(content(&editor, id), "xabc\n");
    }

    // Why: a bad edit among good ones must leave the buffer untouched
    // (atomic), and each kind of bad position gets a clear error.
    #[test]
    fn a_bad_edit_rejects_the_whole_call() {
        let (mut editor, id) = open("ab\ncd\n");
        let v = editor.buffer(id).unwrap().version().0;
        for bad in [
            replace(at(0, 3), at(0, 3), "x"), // column past the line end
            replace(at(9, 0), at(9, 0), "x"), // line past the buffer
            replace(at(1, 1), at(0, 0), "x"), // end before start
        ] {
            let err = edit(
                &mut editor,
                &params(id, v, vec![replace(at(0, 0), at(0, 1), "Z"), bad]),
            )
            .unwrap_err();
            assert_eq!(err.code, error_codes::INVALID_PARAMS);
        }
        let overlap = vec![
            replace(at(0, 0), at(0, 2), "x"),
            replace(at(0, 1), at(1, 0), "y"),
        ];
        assert!(edit(&mut editor, &params(id, v, overlap)).is_err());
        assert_eq!(content(&editor, id), "ab\ncd\n");
        assert_eq!(editor.buffer(id).unwrap().version().0, v);
    }

    // Why: the end of a line is the column before its break; a plugin that
    // appends at (line, len) must not eat or skip the newline.
    #[test]
    fn the_line_end_is_a_valid_column_and_keeps_the_break() {
        let (mut editor, id) = open("ab\ncd\n");
        let v = editor.buffer(id).unwrap().version().0;
        edit(
            &mut editor,
            &params(id, v, vec![replace(at(0, 2), at(0, 2), "!")]),
        )
        .unwrap();
        assert_eq!(content(&editor, id), "ab!\ncd\n");
    }

    // Why: the version in the answer lets a plugin chain edits without
    // reading the buffer again.
    #[test]
    fn the_answer_carries_the_new_version() {
        let (mut editor, id) = open("a\n");
        let v = editor.buffer(id).unwrap().version().0;
        let first = edit(
            &mut editor,
            &params(id, v, vec![replace(at(0, 1), at(0, 1), "b")]),
        )
        .unwrap();
        assert!(first.version > v);
        edit(
            &mut editor,
            &params(id, first.version, vec![replace(at(0, 2), at(0, 2), "c")]),
        )
        .unwrap();
        assert_eq!(content(&editor, id), "abc\n");
    }

    // Why: an empty edit list is a no-op that must not bump the version
    // (nothing changed) nor add an undo step.
    #[test]
    fn no_edits_is_a_no_op() {
        let (mut editor, id) = open("a\n");
        let v = editor.buffer(id).unwrap().version().0;
        let got = edit(&mut editor, &params(id, v, vec![])).unwrap();
        assert_eq!(got.version, v);
        assert!(!editor.buffer(id).unwrap().can_undo());
    }

    // Why: typing in the buffer while a plugin edits above the cursor must
    // not make the cursor jump off its text.
    #[test]
    fn the_cursor_follows_its_text() {
        let (mut editor, id) = open("one\ntwo\n");
        editor.set_cursor(CharIdx(4)); // start of "two"
        let v = editor.buffer(id).unwrap().version().0;
        edit(
            &mut editor,
            &params(id, v, vec![replace(at(0, 0), at(0, 0), "zero\n")]),
        )
        .unwrap();
        let pos = position_of(&editor, id, editor.cursor());
        assert_eq!((pos.line, pos.col), (2, 0));
    }

    // Why: `editor/state` is how a plugin finds buffer ids and versions.
    #[test]
    fn state_lists_buffers_with_versions() {
        let (editor, id) = open("a\nb\n");
        let modal = ModalEngine::new();
        let got = state(&editor, &modal);
        assert_eq!(got.mode, "normal");
        assert_eq!(got.active, BufferRef(id.0));
        assert!(got.selection.is_none());
        let info = got.buffers.iter().find(|b| b.buffer == got.active).unwrap();
        assert_eq!(info.version, editor.buffer(id).unwrap().version().0);
        assert!(!info.modified);
    }

    fn names(events: &[EditorEventParams]) -> Vec<&str> {
        events.iter().map(|e| e.event.as_str()).collect()
    }

    // Why: nothing changed between two updates, so nothing may be sent.
    #[test]
    fn no_change_sends_nothing() {
        let (editor, _) = open("a\n");
        let modal = ModalEngine::new();
        let a = Watched::take(&editor, &modal);
        assert_eq!(state_events(&a, &a.clone()), [] as [_; 0]);
    }

    // Why: many keystrokes between two updates still give one event of each
    // kind, carrying only the version and cursor, never the text.
    #[test]
    fn many_edits_between_updates_are_one_text_changed() {
        let (mut editor, id) = open("a\n");
        let modal = ModalEngine::new();
        let before = Watched::take(&editor, &modal);
        for _ in 0..5 {
            let v = editor.buffer(id).unwrap().version().0;
            edit(
                &mut editor,
                &params(id, v, vec![replace(at(0, 0), at(0, 0), "x")]),
            )
            .unwrap();
        }
        editor.set_cursor(CharIdx(2));
        let now = Watched::take(&editor, &modal);
        let events = state_events(&before, &now);
        assert_eq!(names(&events), ["TextChanged", "CursorMoved"]);
        assert_eq!(
            events[0].version,
            Some(editor.buffer(id).unwrap().version().0)
        );
        assert_eq!(events[1].cursor, Some(at(0, 2)));
    }

    // Why: a new active buffer has a different version for reasons that are
    // not an edit; it must not look like a text change.
    #[test]
    fn switching_buffers_is_a_cursor_move_not_a_text_change() {
        let (mut editor, _) = open("a\n");
        let modal = ModalEngine::new();
        let before = Watched::take(&editor, &modal);
        let other = editor.open_text("b\nc\n", None);
        editor.switch_buffer(other);
        let events = state_events(&before, &Watched::take(&editor, &modal));
        assert_eq!(names(&events), ["CursorMoved"]);
        assert_eq!(events[0].buffer, Some(BufferRef(other.0)));
    }

    // Why: plugins see the same mode names as in `editor/state`.
    #[test]
    fn a_mode_change_carries_the_mode_name() {
        let (editor, _) = open("a\n");
        let modal = ModalEngine::new();
        let before = Watched::take(&editor, &modal);
        let now = Watched {
            mode: mode_name(Mode::Insert),
            ..before.clone()
        };
        let events = state_events(&before, &now);
        assert_eq!(names(&events), ["ModeChanged"]);
        assert_eq!(events[0].mode.as_deref(), Some("insert"));
    }
}
