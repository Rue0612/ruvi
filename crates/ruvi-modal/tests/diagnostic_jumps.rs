#![forbid(unsafe_code)]
//! `]d` / `[d` jump between diagnostics and report the message.

use ruvi_core::diagnostics::{Diagnostic, DiagnosticSeverity};
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::tx::BufferVersion;
use ruvi_modal::{KeySequence, ModalEngine, ScopeContext};

fn diag(start: usize, severity: DiagnosticSeverity, message: &str) -> Diagnostic {
    Diagnostic {
        range: start..start + 1,
        severity,
        message: message.to_owned(),
        source: Some("rustc".to_owned()),
        code: Some("E1".to_owned()),
        server: "ls".to_owned(),
    }
}

fn run(keys: &str) -> (usize, Option<String>) {
    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    let id = editor.open_text("aaa\nbbb\nccc\n", None);
    editor.set_viewport(40, 10);
    editor.publish_diagnostics(
        id,
        "ls",
        BufferVersion::default(),
        vec![
            diag(4, DiagnosticSeverity::Warn, "second"),
            diag(8, DiagnosticSeverity::Error, "third\nmore"),
        ],
    );
    let ctx = ScopeContext::new(BufferId(1));
    for &kp in KeySequence::parse(keys).expect("keys").as_slice() {
        for action in engine.handle_key(kp, &ctx) {
            let _ = engine.execute_action(action, &mut editor);
        }
    }
    let rope = editor.active_buffer().rope().clone();
    (
        rope.char_to_byte(editor.cursor().0),
        engine.status_message().map(str::to_owned),
    )
}

#[test]
fn next_and_previous_wrap_and_report_the_message() {
    assert_eq!(run("]d"), (4, Some("warning: second [E1]".to_owned())));
    assert_eq!(run("]d]d"), (8, Some("error: third [E1]".to_owned())));
    assert_eq!(run("]d]d]d").0, 4, "wraps forward");
    assert_eq!(run("[d").0, 8, "wraps backward");
    assert_eq!(run("2]d").0, 8, "count");
}
