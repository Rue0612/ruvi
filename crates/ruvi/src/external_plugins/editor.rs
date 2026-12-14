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
use ruvi_core::editor::diagnostics::LocatedDiagnostic;
use ruvi_core::editor::{BufferId, EditorState, VisualSelectionKind};
use ruvi_core::tx::{ChangeSet, Edit, Gravity, Transaction, TxOrigin, UndoGroupId};
use ruvi_modal::{ModalEngine, Mode, VisualKind};
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{
    BufferInfo, BufferRef, CommandRunParams, DEFAULT_MAX_MESSAGE_LEN, DiagnosticSeverity,
    EditorDiagnosticsParams, EditorDiagnosticsResult, EditorEditParams, EditorEditResult,
    EditorEventParams, EditorStateResult, EditorTextParams, EditorTextResult, LineRange,
    PluginDiagnostic, PluginSelection, Position, STALE_VERSION, TextEdit,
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

/// Active visual selection formatted for `SelectionChanged`, if in a visual mode.
fn active_selection(
    editor: &EditorState,
    modal: &ModalEngine,
    buffer: BufferId,
) -> Option<PluginSelection> {
    let sel = modal.visual_selection_snapshot(editor)?;
    let buf = editor.buffer(buffer)?;
    let pos = |line, col| Position { line, col };
    let (mode, start, end) = match sel.kind {
        VisualSelectionKind::Char => {
            let (first, last) = if sel.anchor <= sel.cursor {
                (sel.anchor, sel.cursor)
            } else {
                (sel.cursor, sel.anchor)
            };
            (
                "visual",
                position_of(editor, buffer, first),
                position_of(editor, buffer, last),
            )
        }
        VisualSelectionKind::Line => {
            let (a, b) = (
                position_of(editor, buffer, sel.anchor).line,
                position_of(editor, buffer, sel.cursor).line,
            );
            let (start_line, end_line) = (a.min(b), a.max(b));
            (
                "visual-line",
                pos(start_line, 0),
                pos(end_line, super::open::line_content_chars(buf, end_line)),
            )
        }
        VisualSelectionKind::Block => {
            let a = position_of(editor, buffer, sel.anchor);
            let b = position_of(editor, buffer, sel.cursor);
            let (start_line, end_line) = (a.line.min(b.line), a.line.max(b.line));
            let start_col = a.col.min(b.col);
            let end_col = if sel.block_want_eol {
                (start_line..=end_line)
                    .map(|l| super::open::line_content_chars(buf, l))
                    .max()
                    .unwrap_or(start_col)
            } else {
                a.col.max(b.col)
            };
            (
                "visual-block",
                pos(start_line, start_col),
                pos(end_line, end_col),
            )
        }
    };
    Some(PluginSelection {
        mode: mode.to_owned(),
        start,
        end,
    })
}

/// What the state events (`TextChanged`, `CursorMoved`, `ModeChanged`,
/// `SelectionChanged`) compare between two screen updates. Small and cheap to
/// take: no text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Watched {
    buffer: BufferId,
    version: u64,
    cursor: Position,
    mode: &'static str,
    selection: Option<(BufferId, PluginSelection)>,
}

impl Watched {
    /// The editor's state now.
    #[must_use]
    pub fn take(editor: &EditorState, modal: &ModalEngine) -> Self {
        let buffer = editor.active_buffer_id();
        let selection = active_selection(editor, modal, buffer).map(|sel| (buffer, sel));
        Self {
            buffer,
            version: editor.active_buffer().version().0,
            cursor: position_of(editor, buffer, editor.cursor()),
            mode: mode_name(modal.state().mode),
            selection,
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
    if now.selection != before.selection {
        let (sel_buf, selection) = match &now.selection {
            Some((buf_id, sel)) => (Some(BufferRef(buf_id.0)), Some(sel.clone())),
            None => (
                before
                    .selection
                    .as_ref()
                    .map(|(buf_id, _)| BufferRef(buf_id.0))
                    .or(buffer),
                None,
            ),
        };
        events.push(EditorEventParams {
            buffer: sel_buf,
            selection,
            ..EditorEventParams::named("SelectionChanged")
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
    let len = super::open::line_content_chars(buf, pos.line);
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

fn to_plugin_diagnostic(d: LocatedDiagnostic) -> PluginDiagnostic {
    use ruvi_core::diagnostics::DiagnosticSeverity as CoreSev;
    let severity = match d.severity {
        CoreSev::Error => DiagnosticSeverity::Error,
        CoreSev::Warn => DiagnosticSeverity::Warning,
        CoreSev::Info => DiagnosticSeverity::Info,
        CoreSev::Hint => DiagnosticSeverity::Hint,
    };
    PluginDiagnostic {
        buffer: BufferRef(d.buffer.0),
        path: d.path,
        line: d.line,
        col: d.col,
        end_line: d.end_line,
        end_col: d.end_col,
        severity,
        source: d.source,
        code: d.code,
        message: d.message,
    }
}

/// `editor/diagnostics`: diagnostics for one buffer or all open buffers.
///
/// # Errors
/// `INVALID_PARAMS` when `params.buffer` does not name an open buffer.
pub fn handle_editor_diagnostics(
    editor: &EditorState,
    params: EditorDiagnosticsParams,
) -> Result<EditorDiagnosticsResult, ResponseError> {
    let located = match params.buffer {
        Some(buf_ref) => editor
            .buffer_diagnostics(BufferId(buf_ref.0))
            .ok_or_else(|| no_buffer(buf_ref))?,
        None => editor.all_diagnostics(),
    };
    let diagnostics = located.into_iter().map(to_plugin_diagnostic).collect();
    Ok(EditorDiagnosticsResult { diagnostics })
}

/// Builds `command/run` parameters with an optional 0-based inclusive line
/// range, normalizing reversed bounds so `start <= end`.
#[must_use]
pub fn command_run_params(
    name: impl Into<String>,
    args: impl Into<String>,
    range: Option<LineRange>,
) -> CommandRunParams {
    let range = range.map(|r| LineRange {
        start: r.start.min(r.end),
        end: r.start.max(r.end),
    });
    CommandRunParams {
        name: name.into(),
        args: args.into(),
        range,
    }
}

/// 0-based inclusive line range of the active Visual selection, if any.
#[must_use]
pub fn visual_line_range(editor: &EditorState, modal: &ModalEngine) -> Option<LineRange> {
    let sel = modal.visual_selection_snapshot(editor)?;
    let active = editor.active_buffer_id();
    let a = position_of(editor, active, sel.anchor).line;
    let b = position_of(editor, active, sel.cursor).line;
    Some(LineRange {
        start: a.min(b),
        end: a.max(b),
    })
}

/// Resolves a `ruvi-modal` Ex [`ruvi_modal::LineRange`] (e.g. `:'<,'>`, `:1,5`,
/// `:%`) against the active buffer into a 0-based inclusive plugin [`LineRange`].
#[must_use]
pub fn resolve_ex_range(
    editor: &EditorState,
    range: Option<ruvi_modal::LineRange>,
) -> Option<LineRange> {
    let range = range?;
    let (cursor_row, _) = editor.cursor_row_byte_col();
    let (start, end) =
        ruvi_modal::resolve_line_range(editor.active_buffer(), Some(range), cursor_row.0).ok()?;
    Some(LineRange { start, end })
}

#[cfg(test)]
#[path = "editor_tests.rs"]
mod tests;
