//! New lines and typed closers follow the syntax tree (`indents.scm`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ruvi_core::editor::EditorState;
use ruvi_core::treesitter::{GrammarRegistry, install_package, read_manifest};
use ruvi_modal::{KeySequence, ModalEngine, ScopeContext};

/// The buffer's text after typing `keys` into `text`, a JSON file.
fn typed(text: &str, keys: &str, syntax_indent: bool) -> String {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../ruvi-core/tests/fixtures/grammars/json");
    let packages = tempfile::tempdir().unwrap();
    let manifest = read_manifest(&fixture).unwrap();
    install_package(packages.path(), &fixture, None, &manifest).unwrap();
    let registry = GrammarRegistry::new(Some(packages.path().to_path_buf()));

    let mut editor = EditorState::new();
    editor.set_grammar_registry(Arc::new(registry));
    editor.set_syntax_indent(syntax_indent);
    let id = editor.open_text(text, Some(PathBuf::from("test.json")));
    editor.sync_syntax(Duration::from_secs(10));
    let options = editor.buffer_mut(id).unwrap().options_mut();
    options.expandtab = true;
    options.shiftwidth = 2;

    let mut engine = ModalEngine::new();
    engine.set_autopairs(true);
    let ctx = ScopeContext::new(id);
    for &key in KeySequence::parse(keys).unwrap().as_slice() {
        for action in engine.handle_key(key, &ctx) {
            engine.execute_action(action, &mut editor).unwrap();
        }
    }
    editor.active_buffer().rope().to_string()
}

const FLAT: &str = "{\n\"a\": [\n1\n]\n}";

#[test]
fn o_below_an_opening_bracket_goes_one_level_deeper() {
    // The line above has no indent to copy: the tree gives it.
    assert_eq!(
        typed(FLAT, "2Go0,<Esc>", true),
        "{\n\"a\": [\n    0,\n1\n]\n}"
    );
    assert_eq!(typed(FLAT, "2Go0,<Esc>", false), "{\n\"a\": [\n0,\n1\n]\n}");
}

#[test]
fn shift_o_and_cc_take_the_level_of_the_line() {
    assert_eq!(
        typed(FLAT, "3GO0,<Esc>", true),
        "{\n\"a\": [\n    0,\n1\n]\n}"
    );
    assert_eq!(typed(FLAT, "3Gcc2<Esc>", true), "{\n\"a\": [\n    2\n]\n}");
}

#[test]
fn enter_indents_the_new_line() {
    assert_eq!(typed("[1,\n3\n]", "A<CR>2,<Esc>", true), "[1,\n  2,\n3\n]");
}

#[test]
fn enter_between_a_pair_indents_both_lines() {
    let text = "{\n  \"a\": \n}";
    assert_eq!(
        typed(text, "2GA[<CR>1<Esc>", true),
        "{\n  \"a\": [\n    1\n  ]\n}"
    );
}

#[test]
fn a_closer_typed_first_on_its_line_moves_back() {
    let text = "{\n  \"a\": [\n    1\n}";
    assert_eq!(
        typed(text, "3Go]<Esc>", true),
        "{\n  \"a\": [\n    1\n  ]\n}"
    );
}

#[test]
fn an_untouched_new_line_is_left_empty() {
    assert_eq!(typed(FLAT, "2Go<Esc>", true), "{\n\"a\": [\n\n1\n]\n}");
}

#[test]
fn a_count_indents_every_line_it_opens() {
    assert_eq!(typed("[\n]", "3o1,<Esc>", true), "[\n  1,\n  1,\n  1,\n]");
}
