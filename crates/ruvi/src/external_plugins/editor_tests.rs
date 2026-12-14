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
