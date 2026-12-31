//! Output-pane focus, keyboard scrolling, and narrow-viewport guardrails.

use ruvi_core::debug_view::OutputKind;
use ruvi_tui::ui::{CellGrid, CursorShape, UiTheme, gutter_width, render_snapshot_to_grid};

use crate::app::plugin_ui::draw_layers;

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
    for i in 0..count {
        screen
            .run
            .output
            .line(OutputKind::Program, &format!("line {i}"));
    }
    rig.show();
}

#[test]
fn focus_output_and_tab_switch_between_panel_and_output() {
    let mut rig = Rig::stopped();
    rig.command(FOCUS_OUTPUT);
    assert!(rig.host.has_focus());
    let view = rig.editor.debug_view().unwrap();
    assert!(view.output_focused);
    assert_eq!(view.selected, None);
    assert!(view.hints.contains("scroll"), "{}", view.hints);

    rig.key(KeyCode::Tab);
    let view = rig.editor.debug_view().unwrap();
    assert!(!view.output_focused);
    assert!(view.selected.is_some());
    assert!(view.hints.contains("Tab output"), "{}", view.hints);

    rig.key(KeyCode::BackTab);
    let view = rig.editor.debug_view().unwrap();
    assert!(view.output_focused);
    assert_eq!(view.selected, None);

    rig.key(KeyCode::BackTab);
    assert!(!rig.editor.debug_view().unwrap().output_focused);
    assert!(rig.editor.debug_view().unwrap().selected.is_some());
}

#[test]
fn keyboard_scrolls_full_output_buffer_and_preserves_streaming_and_debug_keys() {
    let mut rig = Rig::stopped();
    fill_output(&mut rig, 60);
    rig.command(FOCUS_OUTPUT);

    let last = |rig: &Rig| {
        rig.editor
            .debug_view()
            .unwrap()
            .output
            .last()
            .unwrap()
            .text
            .clone()
    };
    assert_eq!(last(&rig), "line 59");
    assert_eq!(rig.editor.debug_view().unwrap().output_scroll_up, 0);

    // Scroll up past the 13-row window with k, Up, PageUp, Ctrl-u, g/Home.
    rig.key(KeyCode::Char('k'));
    assert_eq!(last(&rig), "line 58");
    rig.key(KeyCode::Up);
    assert_eq!(last(&rig), "line 57");
    rig.key(KeyCode::PageUp);
    let after_page_up = rig.editor.debug_view().unwrap().output_scroll_up;
    assert!(after_page_up > 2);
    key_mod(&mut rig, KeyCode::Char('u'), KeyModifiers::CTRL);
    let after_half_up = rig.editor.debug_view().unwrap().output_scroll_up;
    assert!(after_half_up > after_page_up);

    // Jump to oldest buffered line with g (well past the 13-row window).
    rig.key(KeyCode::Char('g'));
    assert_eq!(last(&rig), "line 0");
    assert_eq!(rig.editor.debug_view().unwrap().output_scroll_up, 59);

    // Scroll down with j, Down, Ctrl-d, PageDown.
    rig.key(KeyCode::Char('j'));
    assert_eq!(last(&rig), "line 1");
    rig.key(KeyCode::Down);
    assert_eq!(last(&rig), "line 2");
    key_mod(&mut rig, KeyCode::Char('d'), KeyModifiers::CTRL);
    let after_half_down = rig.editor.debug_view().unwrap().output_scroll_up;
    assert!(after_half_down < 57);
    rig.key(KeyCode::PageDown);
    let after_page_down = rig.editor.debug_view().unwrap().output_scroll_up;
    assert!(after_page_down < after_half_down);

    // Live output streaming keeps the scrolled viewport anchored.
    let anchored = last(&rig);
    rig.screen()
        .run
        .output
        .line(OutputKind::Program, "live tail");
    rig.show();
    assert_eq!(last(&rig), anchored);

    // Single-key debug actions remain active in output focus.
    let step = Action::Custom(CommandId::new(STEP_OVER));
    assert_eq!(rig.key(KeyCode::F(2)), [HostRequest::Run(step)]);
    assert!(rig.editor.debug_view().unwrap().output_focused);

    // Home / End and G return to oldest / live tail.
    rig.key(KeyCode::Home);
    assert_eq!(last(&rig), "line 0");
    rig.key(KeyCode::End);
    assert_eq!(last(&rig), "live tail");
    assert_eq!(rig.editor.debug_view().unwrap().output_scroll_up, 0);

    rig.key(KeyCode::Char('g'));
    assert_eq!(last(&rig), "line 0");
    rig.key(KeyCode::Char('G'));
    assert_eq!(last(&rig), "live tail");

    // Esc, q, and Ctrl-c all leave focus.
    rig.key(KeyCode::Esc);
    assert!(!rig.host.has_focus());

    rig.command(FOCUS_OUTPUT);
    rig.key(KeyCode::Char('q'));
    assert!(!rig.host.has_focus());

    rig.command(FOCUS_OUTPUT);
    key_mod(&mut rig, KeyCode::Char('c'), KeyModifiers::CTRL);
    assert!(!rig.host.has_focus());
}

#[test]
fn short_terminal_reports_status_without_trapping_output_focus() {
    let mut rig = Rig::new();
    rig.command(FOCUS_OUTPUT);
    assert_eq!(rig.screen().run.message.take().as_deref(), Some(NO_PANEL));
    assert!(!rig.host.has_focus());

    let mut rig = Rig::stopped();
    // Height 10 is below OUTPUT_MIN_ROWS (14), so areas.output is None.
    rig.editor.sync_visible_viewports(100, 10, |_, _| 0);
    assert_eq!(rig.editor.shown_debug_areas().output, None);

    rig.command(FOCUS_OUTPUT);
    assert_eq!(rig.screen().run.message.take().as_deref(), Some(NO_OUTPUT));
    assert!(!rig.host.has_focus());

    // Pressing Tab from the panel also refuses to trap focus in the hidden output.
    rig.command(FOCUS_PANEL);
    rig.editor.sync_visible_viewports(100, 10, |_, _| 0);
    let requests = rig
        .host
        .handle_key(
            KeyPress::new(KeyCode::Tab, KeyModifiers::NONE),
            &rig.editor,
            &rig.registry,
            (100, 10),
        )
        .unwrap();
    assert_eq!(requests, [HostRequest::Message(NO_OUTPUT.to_owned())]);
    assert_eq!(rig.screen().focus, Focus::Panel);
}

#[test]
fn value_window_takes_cursor_priority_over_focused_panel() {
    let mut rig = Rig::stopped();
    rig.command(FOCUS_PANEL);
    rig.editor
        .sync_visible_viewports(TERM.0, TERM.1, gutter_width);
    let snapshot = rig.editor.render_snapshot("NORMAL", None, None);
    let mut grid = CellGrid::new(TERM.0, TERM.1);
    let theme = UiTheme::default();
    render_snapshot_to_grid(&snapshot, &mut grid, &theme);
    let panel = rig.editor.shown_debug_areas().panel.unwrap();
    let panel_cursor = grid.cursor_pos().unwrap();
    assert_eq!(panel_cursor.1, panel.col);
    assert_eq!(grid.cursor_shape(), CursorShape::Block);

    // Opening ValueWindow on top must own the cursor over the docked panel.
    let at = CODE.find("sum").unwrap();
    rig.editor.set_cursor(ruvi_core::coords::CharIdx(at));
    rig.command(VALUE);
    let screen = rig.host.get_mut::<DebugScreen>().unwrap();
    screen.show_value(&rig.editor, Some((2, 50)), std::time::Instant::now());
    screen.render(&mut grid, &theme);
    let value_cursor = grid.cursor_pos().unwrap();
    assert_ne!(value_cursor, panel_cursor);
    assert!(value_cursor.1 >= panel.width);
    assert_eq!(grid.cursor_shape(), CursorShape::Block);
}

/// The panel and the output are part of the editor's frame: having the keys
/// there must not take the cursor off the screen, as a box over it does.
#[test]
fn the_cursor_stays_on_the_focused_panel_and_output() {
    let mut rig = Rig::stopped();
    fill_output(&mut rig, 3);
    for focus in [FOCUS_OUTPUT, FOCUS_PANEL] {
        rig.command(focus);
        let snapshot = rig.editor.render_snapshot("NORMAL", None, None);
        let mut grid = CellGrid::new(TERM.0, TERM.1);
        render_snapshot_to_grid(&snapshot, &mut grid, &UiTheme::default());
        let drawn = grid.cursor_pos();
        assert!(drawn.is_some(), "{focus}");
        draw_layers(None, &rig.host, &rig.editor, &mut grid, &UiTheme::default());
        assert_eq!(grid.cursor_pos(), drawn, "{focus}");
    }
}
