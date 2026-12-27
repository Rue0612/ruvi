use super::*;
use crate::diagnostics::{DiagnosticSeverity, PLUGIN_SERVER_PREFIX};
use crate::editor::EditorState;

const WIDTH: usize = 30;
const TABSTOP: usize = 4;
const TEXT: &str = "owns = [\n    \"a.rs\",\n]\n";

fn found(start: usize, message: &str, server: &str) -> Diagnostic {
    Diagnostic {
        range: start..start + 1,
        severity: DiagnosticSeverity::Error,
        message: message.to_owned(),
        source: None,
        code: None,
        server: server.to_owned(),
    }
}

fn under(message: &str, server: &str, width: usize) -> BTreeMap<BufferRow, Vec<String>> {
    let mut editor = EditorState::new();
    let id = editor.open_text(TEXT, None);
    let buf = editor.buffer(id).unwrap();
    let at = TEXT.find('"').unwrap();
    lines_under(&[found(at, message, server)], buf, (width, TABSTOP))
        .into_iter()
        .map(|(row, lines)| (row, lines.into_iter().map(|line| line.text).collect()))
        .collect()
}

#[test]
fn a_message_goes_under_its_line_and_wraps_to_the_window() {
    let server = format!("{PLUGIN_SERVER_PREFIX}harness");
    let lines = under("two tasks can't own the same code", &server, WIDTH);
    assert_eq!(
        lines[&BufferRow(2)],
        ["╰─ two tasks can't own the", "   same code"]
    );
}

#[test]
fn a_language_server_keeps_its_place_after_the_line() {
    assert!(under("wrong", "rust-analyzer", WIDTH).is_empty());
}

#[test]
fn a_long_message_has_a_limit_and_shows_invisible_characters() {
    let server = format!("{PLUGIN_SERVER_PREFIX}harness");
    let lines = under(&"a\u{202E}b\n".repeat(20), &server, WIDTH);
    let lines = &lines[&BufferRow(2)];
    assert_eq!(lines.len(), MAX_LINES);
    assert_eq!(lines[0], "╰─ a<U+202E>b");
}

#[test]
fn a_word_longer_than_the_line_is_cut_into_lines() {
    assert_eq!(wrap("abcdefgh ij", 3), ["abc", "def", "gh", "ij"]);
}
