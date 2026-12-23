//! Turns what language servers published into the editor's diagnostics.
//!
//! A server's positions refer to the text it last saw, which may be older
//! than the buffer by the time the message arrives. The text of that version
//! is recovered from the buffer's change history (the `pre_image` of the first
//! change after it), the positions are converted there, and
//! [`EditorState::publish_diagnostics`] carries the byte ranges forward to
//! the current text with `map_offset`.

use std::path::Path;

use ruvi_core::buffer::Buffer;
use ruvi_core::diagnostics::{Diagnostic, DiagnosticSeverity};
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_protocols::lsp::lsp_types::{self, DiagnosticSeverity as Lsp, NumberOrString};
use ruvi_protocols::lsp::position::range_to_bytes;
use ruvi_protocols::lsp::sync::DiagnosticsUpdate;

/// Applies `update` to the buffer that shows `update.path`. Returns `false`
/// when no buffer has that path or its history no longer reaches the
/// version the server looked at (the server publishes again after the next
/// change it hears).
pub fn apply(editor: &mut EditorState, update: &DiagnosticsUpdate) -> bool {
    let Some(id) = buffer_for(editor, &update.path) else {
        return false;
    };
    let Some(buf) = editor.buffer(id) else {
        return false;
    };
    let Some(items) = convert(buf, update) else {
        return false;
    };
    editor.publish_diagnostics(id, &update.server, update.version, items)
}

fn buffer_for(editor: &EditorState, path: &Path) -> Option<BufferId> {
    editor.buffer_ids().find(|id| {
        editor
            .buffer(*id)
            .and_then(Buffer::path)
            .and_then(|p| std::path::absolute(p).ok())
            .is_some_and(|p| p == path)
    })
}

/// The diagnostics of `update` as byte ranges of the text at `update.version`.
fn convert(buf: &Buffer, update: &DiagnosticsUpdate) -> Option<Vec<Diagnostic>> {
    let text = match buf.changes_since(update.version)?.next() {
        Some(first) => first.pre_image.clone(),
        None => buf.rope().clone(),
    };
    Some(
        update
            .items
            .iter()
            .map(|d| Diagnostic {
                range: range_to_bytes(&text, d.range, update.encoding),
                severity: severity(d.severity),
                message: d.message.clone(),
                source: d.source.clone(),
                code: d.code.as_ref().map(|c| match c {
                    NumberOrString::Number(n) => n.to_string(),
                    NumberOrString::String(s) => s.clone(),
                }),
                server: update.server.clone(),
            })
            .collect(),
    )
}

/// A missing severity counts as an error, as the LSP spec suggests.
fn severity(severity: Option<lsp_types::DiagnosticSeverity>) -> DiagnosticSeverity {
    match severity {
        Some(Lsp::WARNING) => DiagnosticSeverity::Warn,
        Some(Lsp::INFORMATION) => DiagnosticSeverity::Info,
        Some(Lsp::HINT) => DiagnosticSeverity::Hint,
        _ => DiagnosticSeverity::Error,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use ruvi_core::coords::ByteIdx;
    use ruvi_core::editor::MemoryClipboard;
    use ruvi_core::editor::diagnostics::FloatMode;
    use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};
    use ruvi_protocols::lsp::PositionEncoding;
    use ruvi_protocols::lsp::lsp_types::{Position, Range};

    use super::*;

    fn lsp_diag(line: u32, c0: u32, c1: u32, severity: Lsp, msg: &str) -> lsp_types::Diagnostic {
        lsp_types::Diagnostic {
            range: Range::new(Position::new(line, c0), Position::new(line, c1)),
            severity: Some(severity),
            message: msg.to_owned(),
            ..lsp_types::Diagnostic::default()
        }
    }

    #[test]
    fn a_late_publish_lands_on_the_same_text_after_later_edits() {
        let mut ed = EditorState::with_options(
            ruvi_core::editor::WindowOptions::default(),
            Box::new(MemoryClipboard::new()),
        );
        let path = PathBuf::from("/work/a.rs");
        let id = ed.open_text("fn a() {}\nlet héllo = 1;\n", Some(path.clone()));
        let seen = ed.buffer(id).unwrap().version();
        // The user keeps typing while the server thinks.
        let buf = ed.buffer_mut(id).unwrap();
        let changes =
            ChangeSet::single(Edit::new(ByteIdx(0), ByteIdx(0), "// top\n"), buf.rope()).unwrap();
        buf.commit(Transaction::new(changes, None, None, None, TxOrigin::User))
            .unwrap();

        let update = DiagnosticsUpdate {
            path,
            server: "ls".to_owned(),
            version: seen,
            encoding: PositionEncoding::Utf16,
            // `héllo` on line 1 (UTF-16 columns 4..9).
            items: vec![lsp_diag(1, 4, 9, Lsp::WARNING, "unused")],
        };
        assert!(apply(&mut ed, &update));
        let diags = ed.active_diagnostics();
        assert_eq!(diags.len(), 1);
        assert_eq!(
            ed.active_buffer().rope().byte_slice(diags[0].range.clone()),
            "héllo"
        );
        assert_eq!(diags[0].severity, DiagnosticSeverity::Warn);
    }

    #[test]
    fn a_publish_for_an_unknown_file_or_future_version_is_ignored() {
        let mut ed = EditorState::with_options(
            ruvi_core::editor::WindowOptions::default(),
            Box::new(MemoryClipboard::new()),
        );
        let id = ed.open_text("x\n", Some(PathBuf::from("/work/a.rs")));
        let mut update = DiagnosticsUpdate {
            path: PathBuf::from("/work/other.rs"),
            server: "ls".to_owned(),
            version: ed.buffer(id).unwrap().version(),
            encoding: PositionEncoding::Utf8,
            items: vec![lsp_diag(0, 0, 1, Lsp::ERROR, "e")],
        };
        assert!(!apply(&mut ed, &update));
        update.path = PathBuf::from("/work/a.rs");
        update.version = ed.buffer(id).unwrap().version().next();
        assert!(!apply(&mut ed, &update));
        assert_eq!(ed.active_diagnostics(), [] as [_; 0]);
    }

    fn editor_with_two_diagnostics() -> (EditorState, BufferId) {
        let mut ed = EditorState::with_options(
            ruvi_core::editor::WindowOptions::default(),
            Box::new(MemoryClipboard::new()),
        );
        let path = PathBuf::from("/work/a.rs");
        let id = ed.open_text("let a = 1;\nlet b = 2;\n", Some(path.clone()));
        let update = DiagnosticsUpdate {
            path,
            server: "ls".to_owned(),
            version: ed.buffer(id).unwrap().version(),
            encoding: PositionEncoding::Utf8,
            items: vec![
                lsp_diag(0, 4, 5, Lsp::WARNING, "unused a"),
                lsp_diag(1, 4, 5, Lsp::ERROR, "bad b\nsecond line"),
            ],
        };
        assert!(apply(&mut ed, &update));
        (ed, id)
    }

    #[test]
    fn jumping_opens_a_float_that_closes_when_the_cursor_moves() {
        let (mut ed, _) = editor_with_two_diagnostics();
        ed.jump_diagnostic(true, 2).unwrap();
        let snap = ed.render_snapshot("NORMAL", None, None);
        let float = snap.cursor_float.expect("float after ]d");
        assert_eq!(float.lines.len(), 2, "message lines: {float:?}");
        assert_eq!(float.lines[0].1, "bad b");
        assert_eq!(float.lines[1].1, "second line");
        ed.prune_cursor_float(Some(FloatMode::Normal));
        assert!(
            ed.render_snapshot("NORMAL", None, None)
                .cursor_float
                .is_some()
        );
        ed.set_cursor(ruvi_core::coords::CharIdx(0));
        ed.prune_cursor_float(Some(FloatMode::Normal));
        assert!(
            ed.render_snapshot("NORMAL", None, None)
                .cursor_float
                .is_none()
        );
    }

    #[test]
    fn the_float_closes_outside_normal_mode_and_line_scope_lists_the_line() {
        let (mut ed, _) = editor_with_two_diagnostics();
        assert!(ed.open_diagnostic_float(true));
        ed.prune_cursor_float(Some(FloatMode::Insert));
        assert!(
            ed.render_snapshot("INSERT", None, None)
                .cursor_float
                .is_none()
        );
        assert!(!{
            ed.set_cursor(ruvi_core::coords::CharIdx(10)); // newline of line 0 has no cover
            ed.open_diagnostic_float(false)
        });
    }

    #[test]
    fn the_location_list_holds_every_diagnostic_and_counts_reach_the_snapshot() {
        let (mut ed, _) = editor_with_two_diagnostics();
        assert_eq!(ed.diagnostics_to_loclist(), 2);
        let snap = ed.render_snapshot("NORMAL", None, None);
        assert!(
            snap.windows
                .iter()
                .any(|w| w.diagnostic_counts == [1, 1, 0, 0])
        );
        // The location list window is open and the list is titled.
        assert!(snap.windows.len() >= 2);
    }
}
