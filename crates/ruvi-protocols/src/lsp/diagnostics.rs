//! Conversion helpers for turning LSP diagnostic fields into `ruvi-core`
//! diagnostic types.

use lsp_types::{DiagnosticSeverity, Message};

pub use ruvi_core::diagnostics::DiagnosticSeverity as Severity;

/// The words of a diagnostic's message, plain or marked up.
#[must_use]
pub fn message_text(message: &Message) -> String {
    match message {
        Message::String(text) => text.clone(),
        Message::MarkupContent(markup) => markup.value.clone(),
    }
}

/// Converts an LSP diagnostic severity to [`Severity`]. A missing or
/// unrecognized severity counts as an error, as the spec says clients should.
#[must_use]
pub fn severity_from_lsp(severity: Option<DiagnosticSeverity>) -> Severity {
    match severity {
        Some(DiagnosticSeverity::Warning) => Severity::Warn,
        Some(DiagnosticSeverity::Information) => Severity::Info,
        Some(DiagnosticSeverity::Hint) => Severity::Hint,
        _ => Severity::Error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn severity_from_lsp_maps_all_variants_and_defaults_to_error() {
        assert_eq!(
            severity_from_lsp(Some(DiagnosticSeverity::Error)),
            Severity::Error
        );
        assert_eq!(
            severity_from_lsp(Some(DiagnosticSeverity::Warning)),
            Severity::Warn
        );
        assert_eq!(
            severity_from_lsp(Some(DiagnosticSeverity::Information)),
            Severity::Info
        );
        assert_eq!(
            severity_from_lsp(Some(DiagnosticSeverity::Hint)),
            Severity::Hint
        );
        assert_eq!(severity_from_lsp(None), Severity::Error);
        let unknown: DiagnosticSeverity = serde_json::from_str("99").unwrap();
        assert_eq!(severity_from_lsp(Some(unknown)), Severity::Error);
    }

    #[test]
    fn a_marked_up_message_gives_its_words() {
        let message = Message::MarkupContent(lsp_types::MarkupContent {
            kind: lsp_types::MarkupKind::Markdown,
            value: "`x` is unused".to_owned(),
        });
        assert_eq!(message_text(&message), "`x` is unused");
    }
}
