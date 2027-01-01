//! The cursor stops only on the lines a window says are choices, and a click
//! takes a line.

use std::time::{Duration, Instant};

use ruvi_modal::{KeyCode, KeyModifiers, KeyPress};
use ruvi_protocols::plugin::{Style, View, ViewField, ViewKey};
use ruvi_tui::ui::{KeyModifiers as UiModifiers, MouseButton, MouseEvent, MouseKind};

use super::{PluginViews, SIZES, TERM, screen, span, text};
use crate::external_plugins::views::Outgoing;

/// A heading, two choices, an empty line and a note: lines 1 and 2 can be
/// selected.
fn menu() -> View {
    View {
        title: Some("Models".to_owned()),
        lines: ["heading", "first", "second", "", "a note"]
            .iter()
            .map(|line| vec![span(line, Style::Normal)])
            .collect(),
        list: true,
        selectable: Some(vec![1, 2]),
        keys: vec![ViewKey {
            key: "<CR>".to_owned(),
            action: "choose".to_owned(),
            desc: "choose".to_owned(),
            ..ViewKey::default()
        }],
        ..View::default()
    }
}

fn press(views: &mut PluginViews, code: KeyCode) {
    views.handle_key_inner(KeyPress::new(code, KeyModifiers::NONE), TERM);
}

/// The line the next `<CR>` would send.
fn chosen(views: &mut PluginViews) -> Option<usize> {
    let _ = views.take_outgoing();
    press(views, KeyCode::Enter);
    sent(views)[0]
}

/// The line of each `ui/key` waiting for the plugin.
fn sent(views: &mut PluginViews) -> Vec<Option<usize>> {
    views
        .take_outgoing()
        .into_iter()
        .filter_map(|out| match out {
            Outgoing::Key { params, .. } => Some(params.line),
            _ => None,
        })
        .collect()
}

/// Clicks the left button where `needle` is drawn.
fn click_on(views: &mut PluginViews, needle: &str) -> bool {
    let (grid, _) = screen(views);
    let shown = text(&grid);
    let (row, line) = shown
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains(needle))
        .unwrap_or_else(|| panic!("{needle} is not on the screen:\n{shown}"));
    let column = line[..line.find(needle).unwrap()].chars().count();
    views.click(
        MouseEvent {
            kind: MouseKind::Down(MouseButton::Left),
            column: u16::try_from(column).unwrap(),
            row: u16::try_from(row).unwrap(),
            modifiers: UiModifiers::NONE,
        },
        TERM,
    )
}

#[test]
fn the_cursor_stops_only_on_selectable_lines() {
    let mut views = PluginViews::new(SIZES);
    views.open("store", menu()).unwrap();
    assert_eq!(chosen(&mut views), Some(1), "not the heading");
    press(&mut views, KeyCode::Down);
    press(&mut views, KeyCode::Down);
    press(&mut views, KeyCode::Down);
    assert_eq!(chosen(&mut views), Some(2), "not the note");
    press(&mut views, KeyCode::Home);
    assert_eq!(chosen(&mut views), Some(1));
    press(&mut views, KeyCode::End);
    assert_eq!(chosen(&mut views), Some(2));
}

#[test]
fn a_cursor_the_plugin_puts_on_text_moves_to_a_choice() {
    let mut views = PluginViews::new(SIZES);
    let mut view = menu();
    view.cursor = Some(4);
    views.open("store", view).unwrap();
    assert_eq!(chosen(&mut views), Some(2));
}

#[test]
fn text_past_the_last_choice_still_scrolls_into_view() {
    let mut views = PluginViews::new(SIZES);
    let mut view = menu();
    view.lines
        .extend((0..40).map(|i| vec![span(&format!("note {i}"), Style::Normal)]));
    view.selectable = Some(vec![1, 2]);
    views.open("store", view).unwrap();
    for _ in 0..5 {
        press(&mut views, KeyCode::Down);
    }
    let (grid, _) = screen(&views);
    let shown = text(&grid);
    assert!(!shown.contains("heading"), "{shown}");
    assert!(shown.contains("second"), "the choice stays:\n{shown}");
    for _ in 0..5 {
        press(&mut views, KeyCode::Up);
    }
    assert!(text(&screen(&views).0).contains("heading"));
}

#[test]
fn a_click_on_a_choice_takes_it() {
    let mut views = PluginViews::new(SIZES);
    views.open("store", menu()).unwrap();
    assert!(click_on(&mut views, "second"));
    assert_eq!(sent(&mut views), [Some(2)]);
    assert_eq!(chosen(&mut views), Some(2), "the cursor moved there");
}

#[test]
fn a_click_on_text_or_outside_the_window_does_nothing() {
    let mut views = PluginViews::new(SIZES);
    views.open("store", menu()).unwrap();
    for needle in ["heading", "a note", "Models", "q close"] {
        assert!(!click_on(&mut views, needle), "{needle}");
    }
    let outside = MouseEvent {
        kind: MouseKind::Down(MouseButton::Left),
        column: 0,
        row: 0,
        modifiers: UiModifiers::NONE,
    };
    assert!(!views.click(outside, TERM));
    assert_eq!(sent(&mut views), [] as [Option<usize>; 0]);
    assert_eq!(chosen(&mut views), Some(1));
}

#[test]
fn a_click_on_a_list_without_an_enter_key_only_moves_the_cursor() {
    let mut views = PluginViews::new(SIZES);
    let mut view = menu();
    view.selectable = None;
    view.keys[0].key = "i".to_owned();
    views.open("store", view).unwrap();
    assert!(click_on(&mut views, "a note"), "every line is selectable");
    assert_eq!(sent(&mut views), [] as [Option<usize>; 0]);
    views.handle_key_inner(KeyPress::new(KeyCode::Char('i'), KeyModifiers::NONE), TERM);
    assert_eq!(sent(&mut views), [Some(4)]);
}

#[test]
fn a_click_moves_the_keyboard_between_a_field_and_the_choices() {
    let mut views = PluginViews::new(SIZES);
    let mut view = menu();
    view.selectable = Some(vec![2, 3]);
    view.lines = ["heading", "", "first", "second"]
        .iter()
        .map(|line| vec![span(line, Style::Normal)])
        .collect();
    view.field = Some(ViewField {
        label: "Your key".to_owned(),
        at: Some(1),
        mask: None,
    });
    views.open("store", view).unwrap();
    let writing = |views: &mut PluginViews| {
        press(views, KeyCode::Char('x'));
        std::mem::take(&mut views.take_outgoing()).is_empty() && views.is_writing()
    };
    assert!(click_on(&mut views, "second"));
    assert_eq!(sent(&mut views), [Some(3)]);
    assert!(!writing(&mut views), "the choices have the keyboard");
    assert!(click_on(&mut views, "Your key"));
    assert!(writing(&mut views), "the field has the keyboard");
}

#[test]
fn a_window_with_a_field_takes_a_click_only_once_it_was_seen() {
    let delay = Duration::from_millis(500);
    let mut views = PluginViews::new(SIZES);
    let mut view = menu();
    view.field = Some(ViewField {
        label: "Your key".to_owned(),
        at: Some(1),
        mask: None,
    });
    view.selectable = None;
    views.open("store", view).unwrap();
    let _ = screen(&views);
    views.screen = Some(TERM);
    let opened = Instant::now();
    assert!(!views.takes_click(delay, opened), "not on the screen yet");
    views.note_front(true, opened);
    assert!(!views.takes_click(delay, opened + delay / 2), "too soon");
    assert!(views.takes_click(delay, opened + delay));
    assert!(
        views.takes_click(Duration::ZERO, opened),
        "`0` turns it off"
    );
    let mut plain = PluginViews::new(SIZES);
    plain.open("store", menu()).unwrap();
    assert!(plain.takes_click(delay, opened), "a window without a field");
}
