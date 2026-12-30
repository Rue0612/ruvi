use std::fs;

use tempfile::tempdir;

use super::{Line, is_root, read_line};
use crate::buffer::{Buffer, LineEnding};
use crate::editor::WindowOptions;
use crate::project::{IndentStyle, ProjectError, apply_editorconfig, resolve_editorconfig};

#[test]
fn each_line_is_one_thing() {
    for blank in ["", "  \r\n", "# a = b", "  ; [x]", "\u{a0}\n"] {
        assert_eq!(read_line(blank), Line::Blank, "{blank:?}");
    }
    assert_eq!(read_line(" [*.rs] # why\r\n"), Line::Section("*.rs"));
    assert_eq!(read_line("[a#b]"), Line::Section("a#b"));
    assert_eq!(read_line("[[ab]]"), Line::Section("[ab]"));
    assert_eq!(read_line("  a  =  b c  \r\n"), Line::Setting("a", "b c"));
    assert_eq!(read_line("a=b=c # d"), Line::Setting("a", "b=c # d"));
    assert_eq!(read_line("a=[b] ; c"), Line::Setting("a", "[b]"));
    assert_eq!(read_line("[a]=b"), Line::Setting("[a]", "b"));
    for invalid in ["[]", "a", "[a", "= b", "a =", "\u{feff}[a]"] {
        assert_eq!(read_line(invalid), Line::Invalid, "{invalid:?}");
    }
}

#[test]
fn root_is_said_before_the_first_section() {
    assert_eq!(is_root(""), Some(false));
    assert_eq!(is_root("\u{feff}ROOT = TrUe\n"), Some(true));
    assert_eq!(is_root("root = true\nroot = false\n"), Some(false));
    assert_eq!(is_root("root = true\nroot = perhaps\n"), Some(true));
    assert_eq!(is_root("[*]\nroot = true\n"), Some(false));
    assert_eq!(is_root("root = true\nnothing\n[*]\n"), None);
    // Only one byte order mark is taken away.
    assert_eq!(is_root("\u{feff}\u{feff}root = true\n"), Some(false));
}

#[test]
fn settings_ignore_case_and_unset_takes_one_back() {
    let dir = tempdir().unwrap();
    let rules = "root = true\n[*]\nINDENT_STYLE = TAB\nTab_Width = 3\nEnd_Of_Line = CRLF\n\
                 insert_final_newline = False\n[*]\nend_of_line = UNSET\nunknown = 1\n";
    fs::write(dir.path().join(".editorconfig"), rules).unwrap();
    let options = resolve_editorconfig(&dir.path().join("a.rs")).unwrap();
    assert_eq!(options.indent_style, Some(IndentStyle::Tabs));
    assert_eq!(options.indent_size, Some(3));
    assert_eq!(options.tab_width, Some(3));
    assert_eq!(options.end_of_line, None);
    assert_eq!(options.insert_final_newline, Some(false));
}

#[test]
fn a_size_of_zero_keeps_the_tab_width_for_tabs_only() {
    let dir = tempdir().unwrap();
    let rules = "root = true\n[*]\nindent_size = 0\ntab_width = 6\n";
    fs::write(dir.path().join(".editorconfig"), rules).unwrap();
    let options = resolve_editorconfig(&dir.path().join("a.rs")).unwrap();
    assert_eq!(options.indent_size, None);
    assert_eq!(options.tab_width, Some(6));
}

#[test]
fn a_bad_line_before_the_sections_leaves_the_file_out() {
    let dir = tempdir().unwrap();
    let inner = dir.path().join("in");
    fs::create_dir(&inner).unwrap();
    let outer = "root = true\n[*]\nend_of_line = lf\n";
    fs::write(dir.path().join(".editorconfig"), outer).unwrap();
    fs::write(inner.join(".editorconfig"), "root = true\nbad\n[*]\nx=1\n").unwrap();
    let options = resolve_editorconfig(&inner.join("a.rs")).unwrap();
    assert_eq!(options.end_of_line, Some(LineEnding::Lf));
}

#[test]
fn a_bad_line_in_a_section_is_an_error_with_its_place() {
    let dir = tempdir().unwrap();
    let rules = "root = true\n[*]\nindent_size = 2\n[*.none]\nbad\n";
    fs::write(dir.path().join(".editorconfig"), rules).unwrap();
    let error = resolve_editorconfig(&dir.path().join("a.rs")).unwrap_err();
    assert!(
        matches!(error, ProjectError::EditorConfig { line: 5, .. }),
        "{error}"
    );
}

/// A save adds the last line break by this value, over `fixendofline`
/// (decision 0112): none must stay apart from `false`.
#[test]
fn insert_final_newline_wins_over_the_default_only_when_it_says_so() {
    for (setting, said) in [
        ("insert_final_newline = TRUE", Some(true)),
        ("insert_final_newline = false", Some(false)),
        ("insert_final_newline = unset", None),
        ("insert_final_newline = no", None),
        ("", None),
    ] {
        let dir = tempdir().unwrap();
        let rules = format!("root = true\n[*]\n{setting}\n");
        fs::write(dir.path().join(".editorconfig"), rules).unwrap();
        let options = resolve_editorconfig(&dir.path().join("a.rs")).unwrap();
        assert_eq!(options.insert_final_newline, said, "{setting:?}");
        for default in [false, true] {
            let mut buf = Buffer::new();
            buf.options_mut().insert_final_newline = default;
            apply_editorconfig(&options, &mut WindowOptions::default(), &mut buf);
            let got = buf.options().insert_final_newline;
            assert_eq!(got, said.unwrap_or(default), "{setting:?}");
        }
    }
}
