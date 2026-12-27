use std::collections::BTreeSet;

use ruvi_protocols::plugin::BufferRef;

use super::*;

const TEXT: &str = "owns = [\n    \"a.rs\",\n]\n";

fn entry(line: usize, message: &str) -> SetDiagnostic {
    SetDiagnostic {
        line,
        col: None,
        end_line: None,
        end_col: None,
        severity: Severity::Error,
        code: None,
        message: message.to_owned(),
    }
}

fn opened() -> (EditorState, BufferId) {
    let mut editor = EditorState::new();
    let id = editor.open_text(TEXT, None);
    (editor, id)
}

fn params(id: BufferId, diagnostics: Vec<SetDiagnostic>) -> EditorDiagnosticsSetParams {
    EditorDiagnosticsSetParams {
        buffer: BufferRef(id.0),
        version: None,
        diagnostics,
    }
}

#[test]
fn each_call_replaces_the_list_and_an_empty_one_clears_it() {
    let (mut editor, id) = opened();
    set(&mut editor, "harness", params(id, vec![entry(1, "taken")])).unwrap();
    let marked = editor.buffer_diagnostics(id).unwrap();
    let only = &marked[0];
    assert_eq!(
        (marked.len(), only.line, only.col, only.end_col),
        (1, 1, 4, 11)
    );
    assert_eq!(only.source.as_deref(), Some("harness"));

    set(&mut editor, "harness", params(id, vec![entry(0, "other")])).unwrap();
    assert_eq!(editor.buffer_diagnostics(id).unwrap()[0].message, "other");

    set(&mut editor, "harness", params(id, Vec::new())).unwrap();
    assert_eq!(editor.buffer_diagnostics(id).unwrap().len(), 0);
}

#[test]
fn a_bad_call_changes_nothing() {
    let (mut editor, id) = opened();
    set(&mut editor, "harness", params(id, vec![entry(1, "kept")])).unwrap();

    let past = params(id, vec![entry(0, "new"), entry(9, "past the end")]);
    assert!(set(&mut editor, "harness", past).is_err());
    let mut old = params(id, Vec::new());
    old.version = Some(u64::MAX);
    let refused = set(&mut editor, "harness", old).unwrap_err();
    assert_eq!(refused.code, STALE_VERSION);
    let many = params(id, vec![entry(0, "x"); MAX_SET_DIAGNOSTICS + 1]);
    assert!(set(&mut editor, "harness", many).is_err());

    assert_eq!(editor.buffer_diagnostics(id).unwrap()[0].message, "kept");
}

#[test]
fn the_marks_of_a_plugin_that_stopped_go() {
    let (mut editor, id) = opened();
    set(&mut editor, "one", params(id, vec![entry(0, "one")])).unwrap();
    set(&mut editor, "two", params(id, vec![entry(1, "two")])).unwrap();

    let running = BTreeSet::from(["two".to_owned()]);
    assert!(editor.retain_plugin_diagnostics(&running));
    let left = editor.buffer_diagnostics(id).unwrap();
    assert_eq!((left.len(), left[0].message.as_str()), (1, "two"));
    assert!(!editor.retain_plugin_diagnostics(&running));
}
