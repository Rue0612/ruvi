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

fn feed(editor: &mut EditorState, modal: &mut ModalEngine, keys: &[ruvi_modal::KeyPress]) {
    let ctx = ruvi_modal::ScopeContext::new(editor.active_buffer_id());
    for &kp in keys {
        for act in modal.handle_key(kp, &ctx) {
            modal.execute_action(act, editor).unwrap();
        }
    }
}

fn feed_str(editor: &mut EditorState, modal: &mut ModalEngine, chars: &str) {
    let keys: Vec<_> = chars.chars().map(ruvi_modal::KeyPress::char).collect();
    feed(editor, modal, &keys);
}

fn sel_event(before: &Watched, now: &Watched) -> EditorEventParams {
    state_events(before, now)
        .into_iter()
        .find(|e| e.event == "SelectionChanged")
        .expect("expected SelectionChanged")
}

// Why: `editor/diagnostics` filters by buffer, aggregates all buffers, handles
// empty/unknown buffers, and reports 0-based Unicode char columns for UTF-8.
#[test]
fn diagnostics_filters_aggregates_and_uses_utf8_char_columns() {
    use ruvi_core::diagnostics::{Diagnostic, DiagnosticSeverity as CoreSev};
    let mk = |range, severity, msg: &str| Diagnostic {
        range,
        severity,
        message: msg.to_owned(),
        source: Some("rustc".to_owned()),
        code: Some("E0308".to_owned()),
        server: "ra".to_owned(),
    };
    let query = |ed: &EditorState, buf: Option<BufferRef>| {
        handle_editor_diagnostics(ed, EditorDiagnosticsParams { buffer: buf })
    };
    let mut editor = EditorState::new();
    // "héllo\n" = 7B (6 chars); "🦀rust\n" = 4B emoji + "rust\n". Bytes 11..15 = "rust" (1,1..1,5).
    let b1 = editor.open_text("héllo\n🦀rust\n", Some("/proj/a.rs".into()));
    let b2 = editor.open_text("let x = 1;\n", Some("/proj/b.rs".into()));
    let clean = editor.open_text("clean\n", None);
    let v1 = editor.buffer(b1).unwrap().version();
    let v2 = editor.buffer(b2).unwrap().version();
    assert!(editor.publish_diagnostics(b1, "ra", v1, vec![mk(11..15, CoreSev::Error, "bad")]));
    assert!(editor.publish_diagnostics(b2, "ra", v2, vec![mk(4..5, CoreSev::Warn, "unused")]));

    let one = query(&editor, Some(BufferRef(b1.0))).unwrap();
    assert_eq!(one.diagnostics.len(), 1);
    let d = &one.diagnostics[0];
    assert_eq!(
        (d.buffer, d.line, d.col, d.end_line, d.end_col),
        (BufferRef(b1.0), 1, 1, 1, 5)
    );
    assert_eq!(d.path.as_deref(), Some(std::path::Path::new("/proj/a.rs")));
    assert_eq!(
        (d.severity, d.code.as_deref()),
        (DiagnosticSeverity::Error, Some("E0308"))
    );

    let all = query(&editor, None).unwrap();
    assert_eq!(all.diagnostics.len(), 2);
    assert_eq!(all.diagnostics[1].severity, DiagnosticSeverity::Warning);
    assert_eq!(
        query(&editor, Some(BufferRef(clean.0)))
            .unwrap()
            .diagnostics,
        [] as [_; 0]
    );
    assert_eq!(
        query(&editor, Some(BufferRef(9999))).unwrap_err().code,
        error_codes::INVALID_PARAMS
    );
}

// Why: `SelectionChanged` fires on enter, extension, mode switch, and exit (`None`),
// while staying silent when the selection has not changed.
#[test]
fn selection_changed_tracks_char_line_block_and_exit() {
    use ruvi_modal::{KeyCode, KeyModifiers, KeyPress};
    let (mut editor, id) = open("héllo\nworld\n");
    let mut modal = ModalEngine::new();
    let esc = KeyPress::new(KeyCode::Esc, KeyModifiers::NONE);
    let sel = |mode: &str, start, end| {
        Some(PluginSelection {
            mode: mode.to_owned(),
            start,
            end,
        })
    };

    let w0 = Watched::take(&editor, &modal);
    feed_str(&mut editor, &mut modal, "v");
    let w1 = Watched::take(&editor, &modal);
    let e1 = sel_event(&w0, &w1);
    assert_eq!(
        (e1.buffer, e1.selection),
        (Some(BufferRef(id.0)), sel("visual", at(0, 0), at(0, 0)))
    );
    assert_eq!(state_events(&w1, &w1.clone()), [] as [_; 0]);

    feed_str(&mut editor, &mut modal, "ll");
    let w2 = Watched::take(&editor, &modal);
    assert_eq!(
        sel_event(&w1, &w2).selection,
        sel("visual", at(0, 0), at(0, 2))
    );

    feed_str(&mut editor, &mut modal, "Vj");
    let w3 = Watched::take(&editor, &modal);
    assert_eq!(
        sel_event(&w2, &w3).selection,
        sel("visual-line", at(0, 0), at(1, 5))
    );

    feed(&mut editor, &mut modal, &[esc]);
    let w4 = Watched::take(&editor, &modal);
    let e4 = sel_event(&w3, &w4);
    assert_eq!((e4.buffer, e4.selection), (Some(BufferRef(id.0)), None));

    editor.set_cursor(CharIdx(2));
    feed(&mut editor, &mut modal, &[KeyPress::ctrl('v')]);
    feed_str(&mut editor, &mut modal, "jh");
    let w5 = Watched::take(&editor, &modal);
    assert_eq!(
        sel_event(&w4, &w5).selection,
        sel("visual-block", at(0, 1), at(1, 2))
    );
}

// Why: Wave 3 forwards `:'<,'>` and visual selections to `command/run` as 0-based inclusive ranges.
#[test]
fn command_run_range_helpers_normalize_and_resolve_ranges() {
    use ruvi_modal::{KeyCode, KeyModifiers, KeyPress, LineAddr, LineRange as ExRange};
    let (mut editor, _) = open("l0\nl1\nl2\nl3\n");
    let mut modal = ModalEngine::new();
    let lr = |start, end| Some(LineRange { start, end });

    assert_eq!(
        command_run_params("Ask", "explain", lr(3, 1)).range,
        lr(1, 3)
    );
    assert_eq!(visual_line_range(&editor, &modal), None);

    feed_str(&mut editor, &mut modal, "jVj");
    assert_eq!(visual_line_range(&editor, &modal), lr(1, 2));

    feed(
        &mut editor,
        &mut modal,
        &[KeyPress::new(KeyCode::Esc, KeyModifiers::NONE)],
    );
    let marks = ExRange::Span(LineAddr::Mark('<'), LineAddr::Mark('>'));
    let lines = ExRange::Span(LineAddr::Line(1), LineAddr::Line(3));
    assert_eq!(resolve_ex_range(&editor, Some(marks)), lr(1, 2));
    assert_eq!(resolve_ex_range(&editor, Some(lines)), lr(0, 2));
}
