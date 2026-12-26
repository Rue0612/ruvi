#![forbid(unsafe_code)]
//! `<S-Tab>` in Normal mode (`window.switch_recent`): an Alt+Tab-like switch
//! to the previously used window, across tabs and splits. Insert and
//! command-line `<S-Tab>` keep their own meaning.

use ruvi_core::editor::{EditorState, WindowId};
use ruvi_core::placement::{WindowOpen, WindowPlacement};
use ruvi_modal::{KeySequence, ModalEngine, Mode, ScopeContext};

const TEXT: &str = "zero\none\ntwo\n";

fn editor_with(placement: WindowPlacement) -> EditorState {
    let mut editor = EditorState::new();
    editor.open_text(TEXT, None);
    editor.set_viewport(40, 10);
    editor.set_window_placement(placement);
    editor
}

fn press(engine: &mut ModalEngine, editor: &mut EditorState, keys: &str) {
    let ctx = ScopeContext::new(editor.active_buffer_id());
    for &kp in KeySequence::parse(keys).expect("keys").as_slice() {
        for action in engine.handle_key(kp, &ctx) {
            let _ = engine.execute_action(action, editor);
        }
    }
}

/// Three windows in three tabs, opened in order; returns their ids.
fn three_tabs(engine: &mut ModalEngine, editor: &mut EditorState) -> [WindowId; 3] {
    let first = editor.active_window_id();
    press(engine, editor, ":tabnew<CR>");
    let second = editor.active_window_id();
    press(engine, editor, ":tabnew<CR>");
    let third = editor.active_window_id();
    assert_eq!(editor.tab_count(), 3);
    [first, second, third]
}

/// One press goes to the previous window even in another tab. A focus change
/// by other means (`gt`) ends the chain, so the next press starts over from
/// the window now focused.
#[test]
fn shift_tab_returns_to_the_previous_window_across_tabs() {
    let mut editor = editor_with(WindowPlacement::default());
    let mut engine = ModalEngine::new();
    let [first, second, third] = three_tabs(&mut engine, &mut editor);

    press(&mut engine, &mut editor, "<S-Tab>");
    assert_eq!(editor.active_window_id(), second);
    // Switching tab with `gt` (another focus change) starts a fresh chain.
    press(&mut engine, &mut editor, "gt");
    assert_eq!(editor.active_window_id(), third);
    press(&mut engine, &mut editor, "<S-Tab>");
    assert_eq!(editor.active_window_id(), second);
    assert_eq!(editor.recent_windows(), &[second, third, first]);
}

/// Presses in quick succession walk further back, like holding Alt and
/// tapping Tab.
#[test]
fn quick_presses_go_further_back() {
    let mut editor = editor_with(WindowPlacement::default());
    let mut engine = ModalEngine::new();
    let [first, _, third] = three_tabs(&mut engine, &mut editor);

    press(&mut engine, &mut editor, "<S-Tab><S-Tab>");
    assert_eq!(editor.active_window_id(), first);
    // The window the chain started from is next in line.
    assert_eq!(editor.recent_windows()[1], third);
}

/// The switch also covers splits inside one tab (`open = "split"`).
#[test]
fn works_with_splits_in_one_tab() {
    let mut editor = editor_with(WindowPlacement::uniform(WindowOpen::Split));
    let mut engine = ModalEngine::new();
    let first = editor.active_window_id();
    press(&mut engine, &mut editor, ":vsplit<CR>");
    assert_eq!(editor.tab_count(), 1);
    press(&mut engine, &mut editor, "<S-Tab>");
    assert_eq!(editor.active_window_id(), first);
}

/// A closed window is never a target, and with one window left there is
/// nothing to switch to.
#[test]
fn closed_windows_are_skipped() {
    let mut editor = editor_with(WindowPlacement::default());
    let mut engine = ModalEngine::new();
    let [first, second, _] = three_tabs(&mut engine, &mut editor);
    press(&mut engine, &mut editor, ":close<CR>");
    assert_eq!(editor.active_window_id(), second);
    press(&mut engine, &mut editor, "<S-Tab>");
    assert_eq!(editor.active_window_id(), first);
    press(&mut engine, &mut editor, ":close<CR>");
    assert_eq!(editor.tab_count(), 1);
    assert_eq!(editor.active_window_id(), second);
    press(&mut engine, &mut editor, "<S-Tab>");
    assert_eq!(editor.active_window_id(), second);
}

/// Insert-mode `<S-Tab>` does not switch windows.
#[test]
fn insert_mode_shift_tab_does_not_switch() {
    let mut editor = editor_with(WindowPlacement::default());
    let mut engine = ModalEngine::new();
    let [_, _, third] = three_tabs(&mut engine, &mut editor);
    press(&mut engine, &mut editor, "i<S-Tab>");
    assert_eq!(engine.mode(), Mode::Insert);
    assert_eq!(editor.active_window_id(), third);
}

/// Command-line `<S-Tab>` still drives completion instead of switching.
#[test]
fn cmdline_shift_tab_still_completes() {
    let mut editor = editor_with(WindowPlacement::default());
    let mut engine = ModalEngine::new();
    let [_, _, third] = three_tabs(&mut engine, &mut editor);
    press(&mut engine, &mut editor, ":spl<S-Tab>");
    assert_eq!(engine.mode(), Mode::Command);
    assert_eq!(editor.active_window_id(), third);
}

/// `[keymaps]` can move the action to another key and free `<S-Tab>`.
#[test]
fn action_is_rebindable() {
    use ruvi_modal::keymap_spec::{BindEnv, Binding, bind};
    let no_popups = |_: &str| None;
    let env = BindEnv {
        popup: &no_popups,
        is_command: None,
    };
    let mut editor = editor_with(WindowPlacement::default());
    let mut engine = ModalEngine::new();
    let [_, second, third] = three_tabs(&mut engine, &mut editor);
    let registry = engine.registry_mut();
    bind(registry, "normal", "<S-Tab>", Binding::Unmap, &env).expect("unmap");
    let to = Binding::To {
        action: "window.switch_recent",
        desc: None,
    };
    bind(registry, "normal", "<M-Tab>", to, &env).expect("bind");

    press(&mut engine, &mut editor, "<S-Tab>");
    assert_eq!(editor.active_window_id(), third, "<S-Tab> is free now");
    press(&mut engine, &mut editor, "<M-Tab>");
    assert_eq!(editor.active_window_id(), second);
}
