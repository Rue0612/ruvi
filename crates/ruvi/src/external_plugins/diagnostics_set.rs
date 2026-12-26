//! `editor/diagnostics/set`: what a plugin marks as wrong in a buffer
//! (decision 0053). It is all of the plugin's marks there, in place of the
//! ones before, and it goes when the plugin stops.

use ruvi_core::buffer::Buffer;
use ruvi_core::diagnostics::{Diagnostic, DiagnosticSeverity, PLUGIN_SERVER_PREFIX};
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::{
    DiagnosticSeverity as Severity, EditorDiagnosticsSetParams, Position, STALE_VERSION,
    SetDiagnostic,
};

use super::editor::byte_at;
use super::invalid;
use super::open::line_content_chars;

/// Most entries one call may carry.
pub const MAX_SET_DIAGNOSTICS: usize = 1000;
/// Characters kept of a message.
const MAX_MESSAGE: usize = 1000;
/// Characters kept of a code.
const MAX_CODE: usize = 64;

/// Replaces what `plugin` marks in one buffer.
///
/// # Errors
/// `INVALID_PARAMS` for too many entries, an unknown buffer or a position
/// outside the text; `STALE_VERSION` when `version` is not the buffer's.
/// Nothing changes on error.
pub fn set(
    editor: &mut EditorState,
    plugin: &str,
    params: EditorDiagnosticsSetParams,
) -> Result<(), ResponseError> {
    if params.diagnostics.len() > MAX_SET_DIAGNOSTICS {
        return Err(invalid(format!(
            "at most {MAX_SET_DIAGNOSTICS} diagnostics per call"
        )));
    }
    let id = BufferId(params.buffer.0);
    let server = format!("{PLUGIN_SERVER_PREFIX}{plugin}");
    let buf = editor
        .buffer(id)
        .ok_or_else(|| invalid(format!("no buffer {}", params.buffer.0)))?;
    let version = buf.version();
    if params.version.is_some_and(|wanted| wanted != version.0) {
        return Err(ResponseError::new(
            STALE_VERSION,
            format!("the buffer is at version {}; read it again", version.0),
        ));
    }
    let items = params
        .diagnostics
        .into_iter()
        .map(|entry| diagnostic(buf, plugin, &server, entry))
        .collect::<Result<Vec<_>, _>>()?;
    editor.publish_diagnostics(id, &server, version, items);
    Ok(())
}

/// `entry` with byte offsets into `buf`. Its source is the plugin's name, so
/// that it can't pass for a compiler's.
fn diagnostic(
    buf: &Buffer,
    plugin: &str,
    server: &str,
    entry: SetDiagnostic,
) -> Result<Diagnostic, ResponseError> {
    let rope = buf.rope();
    if entry.line >= rope.len_lines() {
        return Err(invalid(format!(
            "line {} is past the end of the buffer",
            entry.line
        )));
    }
    let col = entry.col.unwrap_or_else(|| {
        let blanks = rope.line(entry.line).chars();
        blanks.take_while(|&c| c == ' ' || c == '\t').count()
    });
    let start = byte_at(
        buf,
        Position {
            line: entry.line,
            col,
        },
    )
    .map_err(invalid)?;
    let end_line = entry.end_line.unwrap_or(entry.line);
    let end_col = entry.end_col.unwrap_or_else(|| {
        if end_line < rope.len_lines() {
            line_content_chars(buf, end_line)
        } else {
            0
        }
    });
    let end = byte_at(
        buf,
        Position {
            line: end_line,
            col: end_col,
        },
    )
    .map_err(invalid)?;
    if end < start {
        return Err(invalid("a diagnostic ends before it starts".to_owned()));
    }
    let severity = match entry.severity {
        Severity::Error => DiagnosticSeverity::Error,
        Severity::Warning => DiagnosticSeverity::Warn,
        Severity::Info => DiagnosticSeverity::Info,
        Severity::Hint => DiagnosticSeverity::Hint,
    };
    Ok(Diagnostic {
        range: start..end,
        severity,
        message: entry.message.chars().take(MAX_MESSAGE).collect(),
        source: Some(plugin.to_owned()),
        code: entry.code.map(|code| code.chars().take(MAX_CODE).collect()),
        server: server.to_owned(),
    })
}

#[cfg(test)]
#[path = "diagnostics_set_tests.rs"]
mod tests;
