//! Render tests of the step card.

use super::{find, grid_text, sample_store};
use crate::ui::PluginRole;
use crate::ui::flow::render_flow;
use crate::ui::grid::{CellGrid, CellModifiers};
use crate::ui::render::UiTheme;
use ruvi_core::flow::FlowStore;

#[test]
fn step_mode_renders_card_with_branches_actions_and_inline_input() {
    let mut store = sample_store();
    let session = store.active_mut().unwrap();
    session.trigger_action_key('r');
    for ch in ['w', 'h', 'y', '?'] {
        session.input_insert_char(ch);
    }
    let snap = store.active_snapshot().unwrap();
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(90, 24);
    render_flow(&snap, &mut grid, &theme);
    let text = grid_text(&grid);
    for part in [
        "Auth Flow",
        "1/3   Plugin codeguide",
        "Explain  Verify Auth",
        "1  invalid",
        "2  valid",
        "why?",
        "Enter send   Esc cancel",
    ] {
        assert!(text.contains(part), "{part:?} in\n{text}");
    }
    assert!(!text.contains("Reply"), "its own keys wait: {text}");
    let (col, row) = find(&grid, "why?").unwrap();
    assert_eq!(grid.get(row, col).unwrap().bg, theme.float_bg);
}

/// The bar has the color of the step's kind, and the last row says the keys.
#[test]
fn a_step_card_says_its_kind_and_keys() {
    let mut store = sample_store();
    let theme = UiTheme::default();
    let draw = |store: &FlowStore, size: (u16, u16)| {
        let mut grid = CellGrid::new(size.0, size.1);
        render_flow(&store.active_snapshot().unwrap(), &mut grid, &theme);
        grid
    };
    let grid = draw(&store, (90, 24));
    let keys = "r Reply   m map   n/p step   q close";
    assert!(find(&grid, keys).is_some(), "{}", grid_text(&grid));
    store.active_mut().unwrap().next_step();
    let grid = draw(&store, (90, 24));
    let (col, row) = find(&grid, "Risk  Bypass Bug").unwrap();
    let bar = grid.get(row, col - 2).unwrap();
    assert_eq!(bar.fg, theme.plugin_fg(PluginRole::Error));
}

/// On a short screen the empty rows go, and never the field or who speaks.
#[test]
fn a_step_card_on_a_short_screen_keeps_its_field() {
    let mut store = sample_store();
    store.active_mut().unwrap().trigger_action_key('r');
    let mut grid = CellGrid::new(60, 8);
    let snap = store.active_snapshot().unwrap();
    render_flow(&snap, &mut grid, &UiTheme::default());
    let text = grid_text(&grid);
    for part in ["Plugin codeguide", "Verify Auth", "Ask AI...", "Esc cancel"] {
        assert!(text.contains(part), "{part:?} in\n{text}");
    }
}

/// A text longer than the field shows the part around the cursor.
#[test]
fn a_long_reply_keeps_its_cursor_in_sight() {
    let mut store = sample_store();
    let session = store.active_mut().unwrap();
    session.trigger_action_key('r');
    for ch in "x".repeat(90).chars().chain("end".chars()) {
        session.input_insert_char(ch);
    }
    let mut grid = CellGrid::new(90, 24);
    let snap = store.active_snapshot().unwrap();
    render_flow(&snap, &mut grid, &UiTheme::default());
    let (col, row) = find(&grid, "xend").unwrap();
    let cursor = grid.get(row, col + 4).unwrap();
    assert!(cursor.modifiers.contains(CellModifiers::REVERSE));
}
