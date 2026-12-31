use ruvi_core::debug_view::OutputKind;

use super::*;

fn key_mod(rig: &mut Rig, code: KeyCode, modifiers: KeyModifiers) -> Vec<HostRequest> {
    let key = KeyPress::new(code, modifiers);
    let requests = rig
        .host
        .handle_key(key, &rig.editor, &rig.registry, TERM)
        .expect("the debugger has the keys");
    rig.show();
    requests
}

fn fill_output(rig: &mut Rig, count: usize) {
    let screen = rig.screen();
    for idx in 0..count {
        screen
            .run
            .output
            .line(OutputKind::Program, &format!("line {idx:02}"));
    }
    rig.show();
}

#[test]
fn focus_output_command_and_tab_switch_between_panes() {
    let mut empty = Rig::new();
    empty.command(FOCUS_OUTPUT);
    assert!(empty.screen().run.message.take().is_some());
    assert!(!empty.host.has_focus());

    let mut rig = Rig::stopped();
    rig.command(FOCUS_OUTPUT);
    assert!(rig.host.has_focus());
    let view = rig.editor.debug_view().unwrap();
    assert!(view.output_view.focused);
    assert!(view.selected.is_none());
    assert!(view.hints.contains("j/k scroll"), "{}", view.hints);
    assert!(view.hints.contains("w wrap"), "{}", view.hints);

    // Tab switches from output to panel.
    rig.key(KeyCode::Tab);
    let view = rig.editor.debug_view().unwrap();
    assert!(!view.output_view.focused);
    assert!(view.selected.is_some());
    assert!(view.hints.contains("Tab output"), "{}", view.hints);

    // Tab switches from panel back to output.
    rig.key(KeyCode::Tab);
    let view = rig.editor.debug_view().unwrap();
    assert!(view.output_view.focused);
    assert!(view.selected.is_none());
}

#[test]
fn keyboard_scrolling_moves_through_buffered_output_and_updates_metadata() {
    let mut rig = Rig::stopped();
    fill_output(&mut rig, 30);
    rig.command(FOCUS_OUTPUT);

    let view = rig.editor.debug_view().unwrap();
    let rows = view.output.len();
    assert!(rows >= 3, "expected visible output rows");
    assert_eq!(view.output.last().unwrap().text, "line 29");
    assert_eq!(view.output_view.total_lines, 30);
    assert_eq!(view.output_view.hidden_below, 0);
    assert_eq!(view.output_view.hidden_above, 30 - rows);

    // Scroll up one line with k and Up.
    rig.key(KeyCode::Char('k'));
    assert_eq!(rig.editor.debug_view().unwrap().output_view.hidden_below, 1);
    rig.key(KeyCode::Up);
    assert_eq!(rig.editor.debug_view().unwrap().output_view.hidden_below, 2);

    // Scroll down one line with j and Down.
    rig.key(KeyCode::Char('j'));
    assert_eq!(rig.editor.debug_view().unwrap().output_view.hidden_below, 1);
    rig.key(KeyCode::Down);
    assert_eq!(rig.editor.debug_view().unwrap().output_view.hidden_below, 0);

    // Ctrl-u / Ctrl-d and PageUp / PageDown.
    key_mod(&mut rig, KeyCode::Char('u'), KeyModifiers::CTRL);
    let after_u = rig.editor.debug_view().unwrap().output_view.hidden_below;
    assert!(after_u > 0);
    key_mod(&mut rig, KeyCode::Char('d'), KeyModifiers::CTRL);
    assert_eq!(rig.editor.debug_view().unwrap().output_view.hidden_below, 0);

    rig.key(KeyCode::PageUp);
    let after_pgup = rig.editor.debug_view().unwrap().output_view.hidden_below;
    assert_eq!(after_pgup, rows);
    rig.key(KeyCode::PageDown);
    assert_eq!(rig.editor.debug_view().unwrap().output_view.hidden_below, 0);

    // g / Home jump to top; G / End jump to bottom.
    rig.key(KeyCode::Char('g'));
    let top = rig.editor.debug_view().unwrap();
    assert_eq!(top.output[0].text, "line 00");
    assert_eq!(top.output_view.hidden_above, 0);
    assert_eq!(top.output_view.hidden_below, 30 - rows);

    rig.key(KeyCode::Char('G'));
    let bottom = rig.editor.debug_view().unwrap();
    assert_eq!(bottom.output.last().unwrap().text, "line 29");
    assert_eq!(bottom.output_view.hidden_below, 0);

    rig.key(KeyCode::Home);
    assert_eq!(rig.editor.debug_view().unwrap().output_view.hidden_above, 0);
    rig.key(KeyCode::End);
    assert_eq!(rig.editor.debug_view().unwrap().output_view.hidden_below, 0);
}

#[test]
fn wrap_toggle_and_horizontal_scrolling_work_in_output_pane() {
    let mut rig = Rig::stopped();
    rig.screen()
        .run
        .output
        .line(OutputKind::Error, &"x".repeat(160));
    rig.show();
    rig.command(FOCUS_OUTPUT);

    let view = rig.editor.debug_view().unwrap();
    assert!(view.output_view.wrap);
    assert_eq!(view.output_view.horizontal_offset, 0);

    // h/l do nothing while wrapped.
    rig.key(KeyCode::Char('l'));
    assert_eq!(
        rig.editor
            .debug_view()
            .unwrap()
            .output_view
            .horizontal_offset,
        0
    );

    // Toggle unwrapped mode with w.
    rig.key(KeyCode::Char('w'));
    let view = rig.editor.debug_view().unwrap();
    assert!(!view.output_view.wrap);
    assert!(view.hints.contains("h/l pan"), "{}", view.hints);

    rig.key(KeyCode::Char('l'));
    let after_l = rig
        .editor
        .debug_view()
        .unwrap()
        .output_view
        .horizontal_offset;
    assert!(after_l > 0);

    rig.key(KeyCode::Right);
    let after_right = rig
        .editor
        .debug_view()
        .unwrap()
        .output_view
        .horizontal_offset;
    assert!(after_right > after_l);

    rig.key(KeyCode::Char('h'));
    assert_eq!(
        rig.editor
            .debug_view()
            .unwrap()
            .output_view
            .horizontal_offset,
        after_l
    );

    rig.key(KeyCode::Char('$'));
    let at_end = rig
        .editor
        .debug_view()
        .unwrap()
        .output_view
        .horizontal_offset;
    assert!(at_end > after_right);

    rig.key(KeyCode::Char('0'));
    assert_eq!(
        rig.editor
            .debug_view()
            .unwrap()
            .output_view
            .horizontal_offset,
        0
    );

    // Re-enabling wrap resets horizontal offset.
    rig.key(KeyCode::Char('$'));
    rig.key(KeyCode::Char('w'));
    let view = rig.editor.debug_view().unwrap();
    assert!(view.output_view.wrap);
    assert_eq!(view.output_view.horizontal_offset, 0);
}

#[test]
fn output_pane_exit_command_line_debug_keys_and_mouse_click() {
    let mut rig = Rig::stopped();
    fill_output(&mut rig, 25);

    // Left click in output focuses it.
    let output_area = rig.editor.shown_debug_areas().output.unwrap();
    let click = MouseEvent {
        kind: MouseKind::Down(MouseButton::Left),
        column: output_area.col + 2,
        row: output_area.row + 1,
        modifiers: ruvi_tui::ui::KeyModifiers::NONE,
    };
    let (taken, _) = rig
        .host
        .handle_mouse_of(PLUGIN_NAME, click, &rig.editor, &rig.registry, TERM)
        .unwrap();
    rig.show();
    assert!(taken);
    assert!(rig.editor.debug_view().unwrap().output_view.focused);

    // Single-press debug keys stay active while output is focused.
    let cont = Action::Custom(CommandId::new(CONTINUE));
    assert_eq!(rig.key(KeyCode::F(5)), [HostRequest::Run(cont)]);
    let toggle = Action::Custom(CommandId::new(TOGGLE_PANEL));
    assert_eq!(rig.key(KeyCode::F(7)), [HostRequest::Run(toggle)]);

    // `:` opens command line.
    let requests = rig.key(KeyCode::Char(':'));
    assert!(matches!(&requests[..], [HostRequest::CommandLine(text)] if text.is_empty()));

    // Esc, q, Ctrl-c return focus to editor.
    rig.key(KeyCode::Esc);
    assert!(!rig.host.has_focus());

    rig.command(FOCUS_OUTPUT);
    rig.key(KeyCode::Char('q'));
    assert!(!rig.host.has_focus());

    rig.command(FOCUS_OUTPUT);
    key_mod(&mut rig, KeyCode::Char('c'), KeyModifiers::CTRL);
    assert!(!rig.host.has_focus());
}
