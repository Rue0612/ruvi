use std::path::PathBuf;

use ruvi_core::breakpoints::Breakpoint;

use super::*;

fn run(id: &str, editor: &mut EditorState) -> (String, PluginHost) {
    let mut modal = ModalEngine::new();
    let mut plugins = PluginHost::new();
    plugins.register(form::plugin_spec());
    run_command(id, editor, &mut modal, &mut plugins);
    let told = modal.status_message().unwrap_or_default().to_owned();
    (told, plugins)
}

#[test]
fn the_key_puts_a_breakpoint_and_takes_it_away() {
    let mut editor = EditorState::new();
    editor.open_text("a\n", Some(PathBuf::from("/nowhere/f.rs")));
    run(TOGGLE_BREAKPOINT, &mut editor);
    assert_eq!(editor.breakpoint_at_cursor(), Some(&Breakpoint::default()));
    run(TOGGLE_BREAKPOINT, &mut editor);
    assert_eq!(editor.breakpoint_at_cursor(), None);
}

#[test]
fn a_text_without_a_file_takes_no_breakpoint() {
    let mut editor = EditorState::new();
    for id in [TOGGLE_BREAKPOINT, EDIT_BREAKPOINT] {
        let (told, plugins) = run(id, &mut editor);
        assert_eq!(told, NO_FILE, "{id}");
        assert!(!plugins.has_focus());
    }
}

#[test]
fn the_other_key_opens_the_form() {
    let mut editor = EditorState::new();
    editor.open_text("a\n", Some(PathBuf::from("/nowhere/f.rs")));
    let (_, plugins) = run(EDIT_BREAKPOINT, &mut editor);
    assert_eq!(plugins.focused(), Some(form::PLUGIN_NAME));
}
