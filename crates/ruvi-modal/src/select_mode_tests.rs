//! Select mode: a snippet's field with its text selected.

use super::*;

/// The state after typing `insert` in Normal mode, going to `field` and
/// typing `keys`: text, cursor and mode.
fn after(text: &str, insert: &str, field: Range<usize>, keys: &str) -> (String, usize, Mode) {
    let (editor, modal) = run(text, insert, field, keys);
    let text = editor.active_buffer().rope().to_string();
    (text, editor.cursor().0, modal.mode())
}

fn run(text: &str, insert: &str, field: Range<usize>, keys: &str) -> (EditorState, ModalEngine) {
    let mut editor = EditorState::new();
    editor.open_text(text, None);
    let mut modal = ModalEngine::new();
    press(&mut modal, &mut editor, insert);
    modal.go_to_field(&mut editor, CharIdx(field.start)..CharIdx(field.end));
    press(&mut modal, &mut editor, keys);
    (editor, modal)
}

fn press(modal: &mut ModalEngine, editor: &mut EditorState, keys: &str) {
    for &key in KeySequence::parse(keys).unwrap().as_slice() {
        let ctx = build_scope_ctx(editor);
        for action in modal.handle_key(key, &ctx) {
            modal.dispatch_action(action, editor).unwrap();
        }
    }
}

#[test]
fn typing_takes_the_place_of_the_selected_text() {
    let field = || 4..8;
    let typed = |keys| after("foo(name)\n", "i", field(), keys);
    let is = |text: &str, cursor, mode| (text.to_owned(), cursor, mode);
    assert_eq!(typed(""), is("foo(name)\n", 7, Mode::Select));
    assert_eq!(typed("xy"), is("foo(xy)\n", 6, Mode::Insert));
    assert_eq!(typed("<BS>"), is("foo()\n", 4, Mode::Insert));
    assert_eq!(typed("<BS>z"), is("foo(z)\n", 5, Mode::Insert));
    assert_eq!(typed("<Esc>"), is("foo(name)\n", 7, Mode::Normal));
    assert_eq!(typed("<Left>x"), is("foo(xe)\n", 5, Mode::Insert));
    assert_eq!(typed("<C-w>"), is("foo(name)\n", 7, Mode::Select));
    assert_eq!(typed("<C-g>d"), is("foo()\n", 4, Mode::Normal));
}

#[test]
fn a_whole_character_is_selected() {
    let family = "👨‍👩‍👧";
    let text = format!("({family})\n");
    let len = family.chars().count();
    let (text, ..) = after(&text, "i", 1..1 + len, "x");
    assert_eq!(text, "(x)\n");
}

#[test]
fn an_empty_field_goes_on_in_insert_mode() {
    let found = after("foo()\n", "i", 4..4, "x");
    assert_eq!(found, ("foo(x)\n".to_owned(), 5, Mode::Insert));
}

#[test]
fn a_field_is_an_insert_of_its_own() {
    // `u` takes back the field, not what was typed before it, and `.` types
    // the field's text again.
    let (mut editor, mut modal) = run("foo(name)\n", "iab", 6..10, "xy<Esc>");
    let text = |editor: &EditorState| editor.active_buffer().rope().to_string();
    assert_eq!(text(&editor), "abfoo(xy)\n");
    press(&mut modal, &mut editor, "u");
    assert_eq!(text(&editor), "abfoo(name)\n");
    press(&mut modal, &mut editor, "<C-r>0.");
    assert_eq!(text(&editor), "xyabfoo(xy)\n");
}

#[test]
fn text_typed_over_goes_to_no_register() {
    let (mut editor, modal) = run("foo(name)\n", "i", 4..8, "x<Esc>");
    let register = modal.read_register(&mut editor, RegisterName::Unnamed);
    assert!(register.is_none_or(|entry| entry.text.is_empty()));
}

#[test]
fn a_paste_takes_the_place_of_the_selected_text() {
    let (mut editor, mut modal) = run("foo(name)\n", "i", 4..8, "");
    for action in modal.handle_paste("x, y".to_owned()) {
        modal.dispatch_action(action, &mut editor).unwrap();
    }
    assert_eq!(editor.active_buffer().rope().to_string(), "foo(x, y)\n");
}

#[test]
fn a_click_goes_on_in_insert_mode() {
    let (mut editor, mut modal) = run("foo(name)\n", "i", 4..8, "");
    modal.mouse_press(&mut editor);
    assert_eq!(modal.mode(), Mode::Insert);
    assert!(modal.visual_selection_snapshot(&editor).is_none());
}

#[test]
fn outside_an_insert_there_is_no_field() {
    let found = after("foo(name)\n", "", 4..8, "");
    assert_eq!(found, ("foo(name)\n".to_owned(), 0, Mode::Normal));
}
