use super::*;
use ruvi_core::buffer::Buffer;
use ruvi_core::diagnostics::Diagnostic;

fn problem(at: usize, severity: DiagnosticSeverity, message: &str) -> Diagnostic {
    Diagnostic {
        range: at..at + 1,
        severity,
        message: message.to_owned(),
        source: Some("rustc".to_owned()),
        code: Some("E1".to_owned()),
        server: "fake".to_owned(),
    }
}

/// `a.rs` with an error and a warning, then `b.rs` with a hint, which is active.
fn editor() -> EditorState {
    let mut editor = EditorState::new();
    let mut open = |name: &str, text: &str, items: Vec<Diagnostic>| {
        editor.open_text(text, Some(PathBuf::from("/p/src").join(name)));
        let id = editor.active_buffer_id();
        let version = editor.active_buffer().version();
        assert!(editor.publish_diagnostics(id, "fake", version, items));
    };
    open(
        "a.rs",
        "one\n\u{e9}\u{e9} two\n",
        vec![
            problem(0, DiagnosticSeverity::Warn, "never used"),
            problem(9, DiagnosticSeverity::Error, "mismatched types\nmore"),
        ],
    );
    open(
        "b.rs",
        "x\n",
        vec![problem(0, DiagnosticSeverity::Hint, "shorter")],
    );
    editor
}

fn source() -> ProblemsSource {
    let mut source = ProblemsSource::new(&editor(), Path::new("/p"), false);
    source.filter("");
    source
}

fn shown(source: &ProblemsSource, query: &str) -> Vec<String> {
    let rows = source.rows(0..source.len(), query);
    let text = |row: &Row<'_>| row.spans.iter().map(|s| s.text.as_ref()).collect();
    rows.iter().map(text).collect()
}

/// Why: the file being edited matters most, then what stops the build.
#[test]
fn the_active_file_comes_first_and_then_the_worst() {
    assert_eq!(
        shown(&source(), ""),
        [
            "src/b.rs:1  shorter  E1",
            "src/a.rs:2  mismatched types  E1",
            "src/a.rs:1  never used  E1",
        ]
    );
}

#[test]
fn typing_finds_by_message_file_or_code_and_enter_goes_there() {
    let mut source = source();
    source.filter("mism");
    assert_eq!(source.count(), "1 of 3");
    let Some(HostRequest::OpenFileAt { path, row, col }) = source.accept(0) else {
        panic!("a file to open");
    };
    assert_eq!(path, Path::new("/p/src/a.rs"));
    assert_eq!((row, col), (1, "\u{e9}\u{e9} ".len()), "a column in bytes");
    source.filter("a.rs");
    assert_eq!(source.len(), 2);
}

#[test]
fn each_row_has_the_mark_of_its_severity() {
    let source = source();
    let marks: Vec<_> = source.rows(0..3, "").iter().map(|r| r.severity).collect();
    assert_eq!(
        marks,
        [
            Some(DiagnosticSeverity::Hint),
            Some(DiagnosticSeverity::Error),
            Some(DiagnosticSeverity::Warn)
        ]
    );
}

#[test]
fn without_problems_it_says_so() {
    let mut editor = EditorState::new();
    editor.open_text("x", None);
    let _: &Buffer = editor.active_buffer();
    let source = ProblemsSource::new(&editor, Path::new("/p"), false);
    assert!(matches!(source.display_state(""), DisplayState::Empty(_)));
}
