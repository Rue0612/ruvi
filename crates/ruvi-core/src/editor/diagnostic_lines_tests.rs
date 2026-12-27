use super::*;
use crate::diagnostics::{DiagnosticSeverity, PLUGIN_SERVER_PREFIX};
use crate::editor::EditorState;

const WIDTH: usize = 30;
const TABSTOP: usize = 4;
const TEXT: &str = "owns = [\n    \"a.rs\",\n]\n";

fn found_with(
    start: usize,
    severity: DiagnosticSeverity,
    message: &str,
    server: &str,
) -> Diagnostic {
    Diagnostic {
        range: start..start + 1,
        severity,
        message: message.to_owned(),
        source: None,
        code: None,
        server: server.to_owned(),
    }
}

fn under_with(
    severity: DiagnosticSeverity,
    message: &str,
    server: &str,
    width: usize,
) -> BTreeMap<BufferRow, Vec<String>> {
    let mut editor = EditorState::new();
    let id = editor.open_text(TEXT, None);
    let buf = editor.buffer(id).unwrap();
    let at = TEXT.find('"').unwrap();
    lines_under(
        &[found_with(at, severity, message, server)],
        buf,
        (width, TABSTOP),
    )
    .into_iter()
    .map(|(row, lines)| (row, lines.into_iter().map(|line| line.text).collect()))
    .collect()
}

fn under(message: &str, server: &str, width: usize) -> BTreeMap<BufferRow, Vec<String>> {
    under_with(DiagnosticSeverity::Error, message, server, width)
}

#[test]
fn a_message_goes_under_its_line_and_wraps_to_the_window() {
    let server = format!("{PLUGIN_SERVER_PREFIX}harness");
    let lines = under("two tasks can't own the same code", &server, WIDTH);
    assert_eq!(
        lines[&BufferRow(2)],
        ["╰─ E: two tasks can't own", "      the same code"]
    );
}

#[test]
fn severities_have_distinct_non_color_prefixes() {
    let server = format!("{PLUGIN_SERVER_PREFIX}harness");
    for (severity, expected) in [
        (DiagnosticSeverity::Error, "╰─ E: msg"),
        (DiagnosticSeverity::Warn, "╰─ W: msg"),
        (DiagnosticSeverity::Info, "╰─ I: msg"),
        (DiagnosticSeverity::Hint, "╰─ H: msg"),
    ] {
        let lines = under_with(severity, "msg", &server, WIDTH);
        assert_eq!(lines[&BufferRow(2)], [expected]);
    }
}

#[test]
fn narrow_splits_wrap_without_clipping_and_drop_lead_when_tight() {
    let server = format!("{PLUGIN_SERVER_PREFIX}harness");
    // Below 23 columns (old MIN_TEXT + LEAD): indent resets to 0 and text wraps to fit 14 cols.
    let mid = under("alpha beta gamma", &server, 14);
    assert_eq!(
        mid[&BufferRow(2)],
        ["╰─ E: alpha", "      beta", "      gamma"]
    );
    assert!(mid[&BufferRow(2)].iter().all(|l| l.width() <= 14));

    // Narrower than full lead (6 cols): drops LEAD so the severity prefix stays visible.
    let tight = under_with(DiagnosticSeverity::Warn, "ab cd", &server, 5);
    assert_eq!(tight[&BufferRow(2)], ["W: ab", "   cd"]);
    assert!(tight[&BufferRow(2)].iter().all(|l| l.width() <= 5));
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
    assert_eq!(lines[0], "╰─ E: a<U+202E>b");
}

#[test]
fn a_word_longer_than_the_line_is_cut_into_lines() {
    assert_eq!(wrap("abcdefgh ij", 3), ["abc", "def", "gh", "ij"]);
}

#[path = "diagnostic_lines_cache_tests.rs"]
mod cache;
