use ruvi_core::editor::EditorState;

use super::*;
use crate::{KeySequence, ModalEngine, ScopeContext};

fn toggle(filetype: &str, text: &str) -> String {
    let lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    comment_style(filetype).unwrap().toggle(&lines).join("\n")
}

#[test]
fn comments_at_the_smallest_indent() {
    assert_eq!(
        toggle("rust", "  fn a() {\n    b();\n\n  }"),
        "  // fn a() {\n  //   b();\n  //\n  // }"
    );
    assert_eq!(toggle("html", "<b>"), "<!-- <b> -->");
}

#[test]
fn uncomments_only_when_every_line_is_a_comment() {
    assert_eq!(toggle("python", "# a\n  # b"), "a\n  b");
    assert_eq!(toggle("python", "# a\nb"), "# # a\n# b");
    assert_eq!(toggle("python", "# a\n\n# b"), "a\n\nb");
}

#[test]
fn uncommenting_takes_comments_without_the_space_and_leaves_no_blanks() {
    assert_eq!(toggle("rust", "//a"), "a");
    assert_eq!(toggle("rust", "  //"), "");
    assert_eq!(toggle("css", "/*a*/"), "a");
    assert_eq!(toggle("css", "/* a */"), "a");
}

#[test]
fn blank_lines_alone_stay() {
    assert_eq!(toggle("rust", "\n"), "\n");
}

#[test]
fn json_and_unknown_files_have_no_style() {
    assert_eq!(comment_style("json"), None);
    assert_eq!(comment_style("nothing"), None);
}

fn type_keys(
    filetype: Option<&str>,
    text: &str,
    keys: &str,
) -> (String, usize, usize, ModalEngine) {
    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    editor.open_text(text, None);
    let id = editor.active_buffer_id();
    editor
        .buffer_mut(id)
        .unwrap()
        .set_filetype(filetype.map(Into::into));
    let ctx = ScopeContext::new(id);
    for &key in KeySequence::parse(keys).unwrap().as_slice() {
        for action in engine.handle_key(key, &ctx) {
            let _ = engine.execute_action(action, &mut editor);
        }
    }
    let (row, col) = editor.cursor_row_byte_col();
    let text = editor.active_buffer().rope().to_string();
    (text, row.0, col, engine)
}

/// An opened file has no filetype of its own: its name tells the language.
#[test]
fn the_file_name_tells_the_language() {
    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    editor.open_text("x", Some("a.py".into()));
    let ctx = ScopeContext::new(editor.active_buffer_id());
    for &key in KeySequence::parse("gcc").unwrap().as_slice() {
        for action in engine.handle_key(key, &ctx) {
            engine.execute_action(action, &mut editor).unwrap();
        }
    }
    assert_eq!(editor.active_buffer().rope().to_string(), "# x");
}

#[track_caller]
fn check(text: &str, keys: &str, want: &str, row: usize, col: usize) {
    let (got, got_row, got_col, _) = type_keys(Some("rust"), text, keys);
    assert_eq!((got.as_str(), got_row, got_col), (want, row, col), "{keys}");
}

#[test]
fn gcc_comments_lines_and_keeps_the_cursor() {
    check("a\nb\nc", "gcc", "// a\nb\nc", 0, 0);
    check("a\nb\nc", "gccgcc", "a\nb\nc", 0, 0);
    check("a\nb\nc", "2gcc", "// a\n// b\nc", 0, 0);
    check("a\nb\nc", "gccj.", "// a\n// b\nc", 1, 0);
    check("a\nb\nc", "gccu", "a\nb\nc", 0, 0);
}

#[test]
fn gc_takes_motions_text_objects_and_selections() {
    check("a\nb\nc", "gcj", "// a\n// b\nc", 0, 0);
    check("a\nb\n\nc", "gcip", "// a\n// b\n\nc", 0, 0);
    check("a\nb\nc", "Vjgc", "// a\n// b\nc", 0, 0);
    check("a\nb\nc\nd", "Vjgcjj.", "// a\n// b\n// c\n// d", 2, 0);
}

#[test]
fn gc_after_an_operator_is_the_comment_block() {
    check("a\n// b\n// c\nd", "jdgc", "a\nd", 1, 0);
    check("a\n// b\n// c\nd", "jgcgc", "a\nb\nc\nd", 1, 0);
    check("a\n// b", "dgc", "a\n// b", 0, 0);
}

#[test]
fn gcc_says_when_the_file_has_no_comment_style() {
    let (text, _, _, engine) = type_keys(Some("json"), "a", "gcc");
    assert_eq!(text, "a");
    let message = engine.state().status_message.unwrap();
    assert!(message.contains("comment"), "{message}");
}
