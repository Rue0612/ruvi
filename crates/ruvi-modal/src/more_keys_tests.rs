use ruvi_core::editor::EditorState;

use super::*;

fn type_keys(engine: &mut ModalEngine, editor: &mut EditorState, keys: &str) {
    let ctx = ScopeContext::new(editor.active_buffer_id());
    for &key in KeySequence::parse(keys).unwrap().as_slice() {
        for action in engine.handle_key(key, &ctx) {
            let _ = engine.execute_action(action, editor);
        }
    }
}

fn run(text: &str, keys: &str) -> (String, ModalEngine) {
    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    editor.open_text(text, None);
    type_keys(&mut engine, &mut editor, keys);
    let text = editor.active_buffer().rope().to_string();
    (text, engine)
}

/// Neither the keys of an unknown command nor what follows an operator that
/// Ruvi doesn't have may edit the text.
#[test]
fn unknown_keys_never_edit_with_what_is_left_of_them() {
    for keys in [
        "<leader>x",
        "<leader>ux",
        "<leader>uD",
        "gy",
        "gz",
        "zx",
        "Zx",
        "]x",
        "[p",
        "dzx",
        "d]p",
        "dZx",
        "d<C-w>x",
        "<C-w>x",
        "<C-w>gx",
        "gqip",
        "gqq",
        "gwap",
        "gww",
        "=ip",
        "==",
        "=G",
        "!ip",
        "!!",
        "zfip",
        "g@iw",
        "Vgq",
        "V=",
        "vzx",
    ] {
        let (text, engine) = run("one two\n\nthree", keys);
        // Only an operator ends Visual mode.
        let mode = match keys {
            "vzx" => Mode::Visual(VisualKind::Char),
            _ => Mode::Normal,
        };
        assert_eq!(text, "one two\n\nthree", "{keys} edited the text");
        assert_eq!(engine.mode(), mode, "{keys}");
        let message = engine.state().status_message;
        assert!(message.is_some(), "{keys} says nothing");
    }
}

#[test]
fn unknown_keys_are_named_in_the_message() {
    for (keys, want) in [
        ("<leader>ux", "No command for <Space>ux"),
        ("dzx", "No command for dzx"),
        ("gqip", "Ruvi doesn't have gq yet"),
        ("i<C-g>x", "No command for <C-g>x"),
        ("i<C-x>f", "Ruvi doesn't have <C-x> yet"),
    ] {
        let (_, engine) = run("one", keys);
        assert_eq!(engine.state().status_message.as_deref(), Some(want));
    }
}

#[test]
fn insert_mode_never_types_what_is_left_of_a_key() {
    for keys in [
        "i<C-x>s<Esc>",
        "i<C-g>x<Esc>",
        "i<C-r>=<Esc>",
        "i<C-r>!<Esc>",
        "i<C-k>a:<Esc>",
        "i<C-Bslash><C-x><Esc>",
        "i<C-v><Esc><Esc>",
        "i<C-r><Esc><Esc>",
    ] {
        if KeySequence::parse(keys).is_err() {
            continue;
        }
        assert_eq!(run("one", keys).0, "one", "{keys} typed something");
    }
}

/// Neovim waits for the key after `g` as long as it takes; timing out would
/// leave a slow `u` to undo.
#[test]
fn vims_own_prefixes_never_time_out() {
    for keys in ["g", "z", "]", "gr", "dg", "<C-w>"] {
        let (_, engine) = run("one", keys);
        assert_eq!(engine.pending_timeout(), None, "{keys}");
    }
}

#[test]
fn the_mode_is_named_replace_while_it_replaces() {
    let (_, engine) = run("one", "R");
    assert_eq!(engine.mode_label(), "REPLACE");
    let (_, engine) = run("one", "Rx<Esc>");
    assert_eq!(engine.mode_label(), "NORMAL");
    let (_, engine) = run("one", "i");
    assert_eq!(engine.mode_label(), "INSERT");
}

#[test]
fn a_command_after_ctrl_o_that_does_not_exist_goes_back_to_insert() {
    let (text, engine) = run("one", "ia<C-o>gyb");
    assert_eq!((text.as_str(), engine.mode()), ("abone", Mode::Insert));
}

/// On a text the user can't change, a key that starts typing leaves Normal
/// mode alone and says why, even when the text is empty, as under a map.
#[test]
fn no_key_starts_typing_in_a_text_that_cannot_change() {
    for text in ["", "one two\nthree\n"] {
        for keys in [
            "i", "a", "I", "A", "o", "O", "s", "S", "C", "cc", "cw", "ciw", "R", "gi", "gI", "3i",
            "vc", "<C-v>I", "<C-v>A", ".",
        ] {
            let mut engine = ModalEngine::new();
            let mut editor = EditorState::new();
            let id = editor.open_text(text, None);
            assert!(editor.set_scratch(id));
            type_keys(&mut engine, &mut editor, keys);
            assert_ne!(engine.mode(), Mode::Insert, "{keys} on {text:?}");
            let said = engine.status_message().unwrap_or_default();
            assert!(said.starts_with("E21"), "{keys} on {text:?}: {said:?}");
        }
    }
}
